//! `followUp`, `followUps` and `followUpCancel`: the owner run's follow-up tools (designs/2026-12-08-follow-ups 5).
//!
//! Owner token only, with no room-run exception (`feedPost` has one; a room is other people's, and a follow-up runs as the
//! owner's agent), and refused when the token names a room. The agent and the source come from the token, never from the
//! request: whatever agent, chat or `ownerRequested` a request names is not read. Not on the member or bot method lists, and
//! no device method calls them.
//!
//! `{"token", "method": "followUp", "at", "reason", "task", "key"?, "topic"?, "urgent"?, "requestedBy"?, "expires"?,
//! "untilCard"?}` answers `{"ok": true, "id", "jobId", "at", "ownerRequested", "replaced"}` or `{"ok": false, "reason":
//! "cap"|"horizon"|"past"|"room"|"not-owner"|"schedules-off"|"bad-input", "detail"}`. `at` and `expires` are ms since the epoch or
//! an RFC 3339 time. `requestedBy: "self"` can only keep the plain rules; it never raises them.

use super::{Response, RunIdentity, TokenScope};
use crate::followups::{self, CoreJobs, Request, Who};
use crate::hub::Hub;
use serde_json::{Value, json};
use std::sync::Arc;

/// The longest text of a request, in bytes. Longer than the other methods' limit: the task and reason are capped in characters
/// (2000, 200) by the judge, and a CJK task of 2000 characters is 6000 bytes.
const TEXT_MAX: usize = 16 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    Create(Box<RequestArgs>),
    List,
    Cancel(String),
}

/// A create as the request line gave it (times parsed); `Request` is built from it in [`answer`].
#[derive(Debug, PartialEq, Eq)]
pub struct RequestArgs {
    pub at: i64,
    pub reason: String,
    pub task: String,
    pub key: Option<String>,
    pub topic: Option<String>,
    pub urgent: bool,
    pub self_only: bool,
    pub expires: Option<i64>,
    pub until_card: Option<String>,
}

pub(super) fn time(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => {
            s.parse::<i64>().ok().or_else(|| chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp_millis()))
        }
        _ => None,
    }
}

/// Checks a follow-up request line. Every refusal here reads as "not authorized" or "bad request", like the other methods'.
pub fn parse(method: &str, req: &Value, identity: &RunIdentity) -> Result<Call, Response> {
    // One refusal shape for the tool, as the create's own: `{ok: false, reason, detail}`.
    let refuse = |reason: &str, detail: &str| Response::Line(json!({"ok": false, "reason": reason, "detail": detail}));
    if identity.scope != TokenScope::OwnerAsk {
        return Err(refuse("not-owner", "only the owner's own agent can set a follow-up"));
    }
    if identity.room.is_some() {
        return Err(refuse("room", "a follow-up can't be set from a group room"));
    }
    let bad = || refuse("bad-input", "the request is missing something or has the wrong type");
    let text = |k: &str| -> Result<Option<String>, Response> {
        match &req[k] {
            Value::Null => Ok(None),
            Value::String(s) if s.len() <= TEXT_MAX => Ok(Some(s.clone())),
            _ => Err(bad()),
        }
    };
    match method {
        "followUps" => Ok(Call::List),
        "followUpCancel" => Ok(Call::Cancel(text("id")?.filter(|i| !i.is_empty()).ok_or_else(bad)?)),
        _ => {
            let flag = |k: &str| match &req[k] {
                Value::Null => Ok(false),
                Value::Bool(b) => Ok(*b),
                _ => Err(bad()),
            };
            let at = time(&req["at"]).ok_or_else(bad)?;
            let expires = match &req["expires"] {
                Value::Null => None,
                v => Some(time(v).ok_or_else(bad)?),
            };
            Ok(Call::Create(Box::new(RequestArgs {
                at,
                reason: text("reason")?.ok_or_else(bad)?,
                task: text("task")?.ok_or_else(bad)?,
                key: text("key")?,
                topic: text("topic")?,
                urgent: flag("urgent")?,
                self_only: matches!(req["requestedBy"].as_str(), Some("self")),
                expires,
                until_card: text("untilCard")?,
            })))
        }
    }
}

/// Answers one follow-up call for the run `identity` stands for. Blocking work (the core, the store) runs off the workers.
pub async fn answer(hub: &Arc<Hub>, identity: &RunIdentity, call: Call) -> Value {
    let (hub, identity) = (hub.clone(), identity.clone());
    let done = tokio::task::spawn_blocking(move || {
        let who = Who {
            agent: &identity.agent,
            run_id: &identity.run_id,
            session: &identity.session,
            interactive: identity.interactive,
            schedule: identity.schedule.as_deref(),
            owner_channel: identity.owner_channel,
            owner: identity.scope == TokenScope::OwnerAsk,
            room: identity.room.is_some(),
        };
        let (store, jobs, now) = (&hub.store, CoreJobs::new(&hub), followups_now());
        match call {
            Call::Create(a) => {
                let r = Request {
                    at: a.at,
                    reason: a.reason,
                    task: a.task,
                    key: a.key,
                    topic: a.topic,
                    urgent: a.urgent,
                    self_only: a.self_only,
                    expires: a.expires,
                    until_card: a.until_card,
                };
                followups::create(store, &jobs, &who, &r, now).map_or_else(|e| e.json(), |c| c.json())
            }
            Call::List => followups::pending_json(store, &identity.agent),
            Call::Cancel(id) => match followups::cancel_by_agent(store, &jobs, &who, &id, now) {
                Ok(()) => json!({"ok": true}),
                Err(e) => e.json(),
            },
        }
    })
    .await;
    done.unwrap_or_else(|_| json!({"ok": false, "reason": "bad-input", "detail": "the follow-up call failed"}))
}

fn followups_now() -> i64 {
    crate::store::now_ms()
}
