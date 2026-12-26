//! The create path and the agent's own list and cancel. One lock (`LOCK`) is held across a create's check, row, job write and
//! mark, and across every sweep, so two runs racing see each other's rows and a sweep never meets a half-made one.

use super::caps::{self, Verdict};
use super::jobs::Jobs;
use super::sweep::end_row;
use super::{job_id, now_ms, source, task_hash};
use crate::store::{FollowUp, Store};
use serde_json::{Value, json};
use std::sync::Mutex;

pub(super) static LOCK: Mutex<()> = Mutex::new(());

/// Whom the token stands for, as the host fixed it when the token was issued.
#[allow(clippy::struct_excessive_bools)] // one flag per signal the token carries
pub struct Who<'a> {
    pub agent: &'a str,
    pub run_id: &'a str,
    pub session: &'a str,
    pub interactive: bool,
    /// The job this run is a turn of, `<agent>:<job>:<engine>` (the token's, fixed where it was issued).
    pub schedule: Option<&'a str>,
    /// A chat channel's one-to-one thread answering the owner's own message (the token's, fixed where it was issued).
    pub owner_channel: bool,
    /// An owner token (`TokenScope::OwnerAsk`).
    pub owner: bool,
    /// Whether the token names a room.
    pub room: bool,
}

/// What the agent asked for. `at` and `expires` are ms since the epoch.
pub struct Request {
    pub at: i64,
    pub reason: String,
    pub task: String,
    pub key: Option<String>,
    pub topic: Option<String>,
    pub urgent: bool,
    /// The agent says it set this itself (`requestedBy: "self"`): never raises anything, only keeps the plain rules.
    pub self_only: bool,
    pub expires: Option<i64>,
    pub until_card: Option<String>,
}

/// A refusal: `reason` is one of cap, horizon, past, room, not-owner, schedules-off, bad; `detail` is a plain sentence.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    pub reason: &'static str,
    pub detail: String,
}

impl Refused {
    pub fn new(reason: &'static str, detail: impl Into<String>) -> Self {
        Self { reason, detail: detail.into() }
    }

    pub fn json(&self) -> Value {
        json!({"ok": false, "reason": self.reason, "detail": self.detail})
    }
}

#[derive(Debug)]
pub struct Created {
    pub id: String,
    pub job_id: String,
    pub at: i64,
    pub owner_requested: bool,
    pub replaced: bool,
}

impl Created {
    pub fn json(&self) -> Value {
        json!({"ok": true, "id": self.id, "jobId": self.job_id, "at": self.at, "ownerRequested": self.owner_requested,
               "replaced": self.replaced})
    }
}

pub fn create(store: &Store, jobs: &dyn Jobs, who: &Who<'_>, req: &Request, now: i64) -> Result<Created, Refused> {
    if !who.owner {
        return Err(Refused::new("not-owner", "only the owner's own agent can set a follow-up"));
    }
    if who.room {
        return Err(Refused::new("room", "a follow-up can't be set from a group room"));
    }
    if !jobs.on() {
        return Err(Refused::new("schedules-off", "schedules aren't running on this Mac yet"));
    }
    let (reason, task) = (req.reason.trim(), req.task.trim());
    if reason.is_empty() || reason.chars().count() > caps::REASON_MAX {
        return Err(Refused::new("bad-input", format!("the reason is 1 to {} characters", caps::REASON_MAX)));
    }
    if task.is_empty() || task.chars().count() > caps::TASK_MAX {
        return Err(Refused::new("bad-input", format!("the task is 1 to {} characters", caps::TASK_MAX)));
    }
    let key = match req.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) if k.len() <= 128 => k.to_owned(),
        Some(_) => return Err(Refused::new("bad-input", "the key is at most 128 characters")),
        None => task_hash(&format!("{reason}\0{task}"))[..16].to_owned(),
    };
    let _lock = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let origin = source::origin(store, jobs, who)?;
    if let Some(engine) = origin.chat_only {
        return Err(Refused::new("bad-input", format!("{engine} can't run a follow-up: it only chats")));
    }
    let owner_requested = origin.owner_requested && !req.self_only;
    let old = store.fu_set_for_key(who.agent, &key).map_err(|e| db(&e))?;
    let pending = store
        .fu_pending(who.agent)
        .map_err(|e| db(&e))?
        .iter()
        // The two classes have caps of their own (design 3): what the agent set does not use up what the owner asked for.
        .filter(|r| r.owner_requested == owner_requested && Some(&r.id) != old.as_ref().map(|o| &o.id))
        .count();
    // Only a follow-up's own run is counted: that is the loop (a follow-up that sets the next one, forever).
    let from_followup = !owner_requested && runs_for_followup(who);
    let today =
        from_followup.then(|| i64::try_from(followup_run_made(store, who.agent, now).len()).unwrap_or(i64::MAX));
    match caps::judge(req.at, now, i64::try_from(pending).unwrap_or(i64::MAX), today) {
        Verdict::Ok => {}
        Verdict::Past => {
            return Err(Refused::new("past", "that time is too soon or already past; pick a time a few minutes ahead"));
        }
        Verdict::Horizon => return Err(Refused::new("horizon", "that time is too far ahead")),
        Verdict::Cap(why) => return Err(Refused::new("cap", why)),
    }
    let grace = caps::grace(owner_requested, req.urgent);
    let natural = req.at + grace;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let job = job_id(who.agent, &key);
    let trigger = json!({"type": "once", "at": req.at});
    // A replace keeps the first row's day: a planner that reruns every morning is one follow-up, not twenty.
    let created_at = old.as_ref().filter(|o| !o.owner_requested).map_or(now, |o| o.created_at);
    let row = FollowUp {
        id: id.clone(),
        agent: who.agent.to_owned(),
        key,
        job_id: job.clone(),
        trigger_json: trigger.to_string(),
        task_hash: task_hash(task),
        state: "setting".into(),
        set_by_kind: origin.kind.to_owned(),
        set_by_run: Some(who.run_id.to_owned()).filter(|r| !r.is_empty()),
        owner_requested,
        urgent: req.urgent,
        reason: reason.to_owned(),
        topic: req.topic.clone().filter(|t| !t.is_empty()),
        source_chat: origin.chat,
        source_thread: origin.thread,
        source_entry: origin.entry,
        source_excerpt: origin.excerpt,
        at_ms: req.at,
        expires_at: req.expires.map_or(natural, |e| e.min(natural)),
        until_card: req.until_card.clone().filter(|c| !c.is_empty()),
        created_at,
        set_at: None,
        ended_at: None,
        ended_kind: None,
        ended_why: None,
        reply_chat: None,
        reply_entry: None,
    };
    store.fu_insert(&row).map_err(|e| db(&e))?;
    let mut put = json!({"id": job, "trigger": trigger, "task": task,
                         "name": reason.chars().take(caps::NAME_MAX).collect::<String>()});
    if let Some((harness, model, effort)) = &origin.engine {
        put["harness"] = json!(harness);
        if let Some(m) = model {
            put["model"] = json!(m);
        }
        if let Some(e) = effort {
            put["effort"] = json!(e);
        }
    }
    if let Err(why) = jobs.put(who.agent, &put) {
        let _ = store.fu_end(&id, "failed", "the job could not be written", now_ms());
        return Err(Refused::new("schedules-off", format!("the schedule wasn't written: {why}")));
    }
    store.fu_mark_set(&id, old.as_ref().map(|o| o.id.as_str()), now_ms()).map_err(|e| db(&e))?;
    if from_followup {
        let mut made = followup_run_made(store, who.agent, now);
        made.push(now);
        if let Err(error) = store.kv_set(&made_key(who.agent), &json!(made).to_string()) {
            tracing::warn!(%error, "couldn't keep the follow-up loop count");
        }
    }
    Ok(Created { id, job_id: job, at: req.at, owner_requested, replaced: old.is_some() })
}

/// Whether the run is a turn of a follow-up's own job (`schedule:<agent>:fu-...:<engine>`).
fn runs_for_followup(who: &Who<'_>) -> bool {
    let rest = who.schedule.or_else(|| who.session.strip_prefix("run:o:schedule:"));
    let mut parts = rest.unwrap_or_default().split(':');
    matches!((parts.next(), parts.next()), (Some(a), Some(job)) if a == who.agent && job.starts_with("fu-"))
}

fn made_key(agent: &str) -> String {
    format!("followup.fromfu.{agent}")
}

/// When this agent's follow-up runs set follow-ups in the last day (a cancel does not refund).
fn followup_run_made(store: &Store, agent: &str, now: i64) -> Vec<i64> {
    let all: Vec<i64> = store.kv_get(&made_key(agent)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    all.into_iter().filter(|t| *t > now - 24 * 3_600_000).collect()
}

fn db(e: &anyhow::Error) -> Refused {
    tracing::warn!(error = format!("{e:#}"), "follow-ups: database");
    Refused::new("bad-input", "the follow-up store is unavailable right now")
}

/// The agent's pending follow-ups, as the tool shows them.
pub fn pending_json(store: &Store, agent: &str) -> Value {
    let rows = store.fu_pending(agent).unwrap_or_default();
    json!({"ok": true, "followUps": rows.iter().map(|r| json!({
        "id": r.id, "key": r.key, "at": r.at_ms, "reason": r.reason, "topic": r.topic, "urgent": r.urgent,
        "ownerRequested": r.owner_requested,
    })).collect::<Vec<_>>()})
}

/// The agent cancels one of its own (by id or key): the job first, then the row.
pub fn cancel_by_agent(store: &Store, jobs: &dyn Jobs, who: &Who<'_>, id: &str, now: i64) -> Result<(), Refused> {
    if !who.owner {
        return Err(Refused::new("not-owner", "only the owner's own agent can cancel a follow-up"));
    }
    if who.room {
        return Err(Refused::new("room", "a follow-up can't be cancelled from a group room"));
    }
    let _lock = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let row = store
        .fu_get(id)
        .or_else(|| store.fu_set_for_key(who.agent, id).ok().flatten())
        .filter(|r| r.agent == who.agent && r.state != "ended")
        .ok_or_else(|| Refused::new("bad-input", "no pending follow-up of this agent has that id"))?;
    end_row(store, jobs, &row, "cancelled", &format!("cancelled by {}", who.agent), now)
        .map_err(|why| Refused::new("schedules-off", format!("the job couldn't be removed: {why}")))
}
