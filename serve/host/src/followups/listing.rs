//! The `followUp` object Routines rows carry (`kithInfo` and `kithSchedules`, contract in `serve/docs/bot-info.md`).
//! A row counts only while its job still has the trigger and task the row set (an edit makes a plain job). A follow-up that
//! ended today stays listed until local midnight, with how it ended, in `followUpsEnded` (its job is gone, so it has no row of
//! its own in `schedules`).

use super::matches;
use crate::store::{FollowUp, Store};
use chrono::{Local, TimeZone};
use serde_json::{Value, json};

/// How long a quote of the owner's message is, for the chip and the row.
const QUOTE_MAX: usize = 160;

/// The object for one row. `state`: `coming`, `fired`, `expired` or `cancelled`.
pub fn object(store: &Store, r: &FollowUp) -> Value {
    let state = match (r.state.as_str(), r.ended_kind.as_deref()) {
        ("ended", Some("fired")) => "fired",
        ("ended", Some("cancelled")) => "cancelled",
        ("ended", _) => "expired",
        _ => "coming",
    };
    let source = r.source_chat.as_ref().map(|c| json!({"chat": c, "thread": r.source_thread, "entry": r.source_entry}));
    let mut o = json!({
        "id": r.id, "jobId": r.job_id, "state": state, "setBy": r.set_by_kind, "reason": r.reason, "at": r.at_ms,
        "source": source, "ownerRequested": r.owner_requested, "urgent": r.urgent, "topic": r.topic,
        "expiresAt": r.expires_at,
        "quote": r.source_excerpt.as_ref().map(|t| t.chars().take(QUOTE_MAX).collect::<String>()),
    });
    // What the notification gate made of its post (`buzz`): `sent`, `silent` (over a cap) or `held` (quiet hours). Nothing
    // until a post of its run went through the gate.
    if let Some(n) = crate::buzz::outcome(store, &r.id) {
        o["notify"] = n;
    }
    if r.state == "ended" {
        o["endedAt"] = json!(r.ended_at);
        o["endedWhy"] = json!(r.ended_why);
        o["reply"] = match (&r.reply_chat, &r.reply_entry) {
            (Some(c), Some(e)) => json!({"chat": c, "entry": e}),
            _ => Value::Null,
        };
    }
    o
}

/// Local midnight before `now`, in ms: where "today" starts.
pub fn midnight(now: i64) -> i64 {
    Local
        .timestamp_millis_opt(now)
        .single()
        .and_then(|t| t.date_naive().and_hms_opt(0, 0, 0))
        .and_then(|d| d.and_local_timezone(Local).earliest())
        .map_or(now - 24 * 3_600_000, |t| t.timestamp_millis())
}

/// Puts `followUp` on the job rows of `info["schedules"]` that are live follow-ups of `agent`, and the ones that ended today
/// in `info["followUpsEnded"]`. Any `followUp` already on a row is removed first: only the host's rows say so.
pub fn annotate(store: &Store, agent: &str, info: &mut Value, now: i64) {
    if let Some(jobs) = info.get_mut("schedules").and_then(Value::as_array_mut) {
        let live = store.fu_pending(agent).unwrap_or_default();
        for job in jobs {
            let Some(obj) = job.as_object_mut() else { continue };
            obj.remove("followUp");
            let hit =
                live.iter().find(|r| r.state == "set" && obj.get("id").and_then(Value::as_str) == Some(&r.job_id));
            if let Some(r) = hit.filter(|r| matches(r, &Value::Object(obj.clone()))) {
                obj.insert("followUp".into(), object(store, r));
            }
        }
    }
    let ended: Vec<Value> = store
        .fu_ended_since(midnight(now))
        .unwrap_or_default()
        .iter()
        .filter(|r| r.agent == agent && !matches!(r.ended_kind.as_deref(), Some("replaced" | "failed")))
        .map(|r| object(store, r))
        .collect();
    if let Some(o) = info.as_object_mut() {
        o.remove("followUpsEnded");
        if !ended.is_empty() {
            o.insert("followUpsEnded".into(), Value::Array(ended));
        }
    }
}
