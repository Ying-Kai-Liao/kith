//! The Routines editor's writes for a kith agent: create or edit one Kith schedule (`kith schedule add`) and read a
//! job's runs (`kith schedule log`). A thin front over the CLI, like `kithSchedule`: kith-sched stays the only writer
//! of jobs. Owner only (not on the member or bot lists); the contract is in `serve/docs/bot-info.md`.
//! `person` is never read from the request: a new job runs as the owner, an edit keeps the job's own person.

use super::kith_info::{bot_agent, kith_only};
use super::str_arg;
use crate::agent::hq;
use crate::detached::switch::Gate;
use crate::hub::Hub;
use crate::routines::{ScheduleDraft, Trigger};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

const RUNS_DEFAULT: u64 = 20;
const RUNS_MAX: u64 = 100;
const TASK_MAX: usize = 4000;
const NAME_MAX: usize = 80;

pub(super) async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "kithScheduleSave" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let built = build(&b, now_ms())?;
            check_gate(&hub.routines.detached.gate(), built.core_only)?;
            let (saved, got) = hq::schedule_add(&name, &built.args, built.id.as_deref()).await?;
            // The owner made this job: a run of it that sets a follow-up counts as the owner's ask, while its task is still this one.
            if let (Ok(info), Some(id)) = (&got.info, &saved) {
                let task = info["schedules"].as_array().and_then(|js| js.iter().find(|j| j["id"] == id.as_str()));
                if let Some(task) = task.and_then(|j| j["task"].as_str()) {
                    // The job is saved already: a mark that could not be written only leaves its follow-ups agent-initiated.
                    if let Err(error) =
                        hub.store.routine_mark_put(&name, id, &crate::followups::task_hash(task), now_ms())
                    {
                        tracing::warn!(error = format!("{error:#}"), agent = %name, job = %id, "routine mark not written");
                    }
                }
            }
            let got = super::kith_info::annotated(hub, &name, got);
            match got.info {
                Ok(info) => json!({"info": info, "fetchedAt": got.fetched_at, "id": saved}),
                Err(e) => json!({"info": null, "error": e, "fetchedAt": got.fetched_at, "id": saved}),
            }
        }
        "kithScheduleRuns" => {
            let name = kith_only(bot_agent(hub, str_arg(&b, "botId")?)?)?;
            let id = optional_id(&b)?;
            let limit = b["limit"].as_u64().unwrap_or(RUNS_DEFAULT).clamp(1, RUNS_MAX) as usize;
            json!({"runs": hq::schedule_log(&name, id.as_deref(), limit).await?})
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// What a save asks of kith-sched: the argv after the agent (no id, no `--json`), the id of an edit, and whether it
/// needs the core's runner.
#[derive(Debug, PartialEq, Eq)]
struct Built {
    args: Vec<String>,
    id: Option<String>,
    core_only: bool,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn optional_id(b: &Value) -> Result<Option<String>> {
    match b["id"].as_str() {
        None => Ok(None),
        Some(id)
            if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-')) =>
        {
            Ok(Some(id.to_owned()))
        }
        Some(_) => bail!("id must be lowercase letters, digits and dashes, up to 64"),
    }
}

/// One word for a flag's value: no space, no leading '-' (it would read as another flag).
fn word(b: &Value, key: &str) -> Result<Option<String>> {
    match &b[key] {
        Value::Null => Ok(None),
        Value::String(w) if !w.is_empty() && !w.starts_with('-') && !w.contains(char::is_whitespace) => {
            Ok(Some(w.clone()))
        }
        _ => bail!("{key} must be one word"),
    }
}

/// The core's trigger JSON for the one trigger a draft or cron stands for. Webhook and event triggers come later.
pub(crate) fn core_trigger(t: &Trigger) -> Result<Value> {
    Ok(match t {
        Trigger::Cron { expression, time_zone } => json!({"type": "cron", "expr": expression, "tz": time_zone}),
        Trigger::Interval { seconds } => json!({"type": "interval", "every": seconds}),
        Trigger::Once { at } => json!({"type": "once", "at": at}),
        Trigger::Webhook | Trigger::Event { .. } => bail!("webhook routines come in a later update"),
    })
}

fn build(b: &Value, now: i64) -> Result<Built> {
    let task = b["task"].as_str().map(str::trim).unwrap_or_default();
    // kith-sched reads flag-shaped words anywhere in its argv, so a task may not start with '-'.
    if task.is_empty() || task.chars().count() > TASK_MAX || task.starts_with('-') {
        bail!("task must be 1 to {TASK_MAX} characters and not start with '-'");
    }
    let id = optional_id(b)?;
    let mut args = Vec::new();
    let mut core_only = false;
    match (b["cron"].as_str(), b.get("draft").filter(|d| !d.is_null())) {
        (Some(cron), None) => {
            let cron = cron.split_whitespace().collect::<Vec<_>>().join(" ");
            let tz = b["tz"].as_str().map(str::trim).filter(|t| !t.is_empty());
            let t = Trigger::Cron { expression: cron.clone(), time_zone: tz.unwrap_or("UTC").to_owned() };
            t.validate(now)?;
            args.extend([cron, task.to_owned()]);
            if let Some(tz) = tz {
                args.extend(["--tz".to_owned(), tz.to_owned()]);
                core_only = true;
            }
        }
        (None, Some(draft)) => {
            if !b["tz"].is_null() {
                bail!("tz goes in the draft's zone when a draft is sent");
            }
            let draft: ScheduleDraft = serde_json::from_value(draft.clone()).map_err(|e| anyhow!("bad draft: {e}"))?;
            let triggers = draft.triggers()?;
            let [trigger] = triggers.as_slice() else {
                bail!("a routine has one trigger for now");
            };
            let json = core_trigger(trigger)?;
            trigger.validate(now)?;
            args.extend([task.to_owned(), "--trigger".to_owned(), json.to_string()]);
            core_only = true;
        }
        _ => bail!("send exactly one of cron or draft"),
    }
    if let Some(name) = b["name"].as_str() {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_MAX || name.starts_with('-') {
            bail!("name must be 1 to {NAME_MAX} characters and not start with '-'");
        }
        args.extend(["--name".to_owned(), name.to_owned()]);
        core_only = true;
    } else if !b["name"].is_null() {
        bail!("name must be text");
    }
    if !b["timeout"].is_null() {
        let secs = b["timeout"].as_u64().filter(|s| (60..=86400).contains(s));
        let secs = secs.ok_or_else(|| anyhow!("timeout must be 60 to 86400 seconds"))?;
        args.extend(["--timeout".to_owned(), secs.to_string()]);
        core_only = true;
    }
    for (key, flag) in [("model", "-m"), ("effort", "-e"), ("harness", "-H")] {
        if let Some(w) = word(b, key)? {
            args.extend([flag.to_owned(), w]);
        }
    }
    Ok(Built { args, id, core_only })
}

/// Held: the schedules are switching, nothing is saved. Own: the host's own runner has no core-only fields.
fn check_gate(gate: &Gate, core_only: bool) -> Result<()> {
    match gate {
        Gate::Held(_) => bail!("schedules are switching, try again shortly"),
        Gate::Own if core_only => {
            bail!(
                "this Mac's schedules can't take that yet (a time zone, interval or one-time time, name or time limit): only a plain cron works until schedules move to the core"
            )
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn built(b: &Value) -> Result<Built> {
        build(b, NOW)
    }

    #[test]
    fn a_plain_cron_is_the_cli_s_own_shape() {
        let got = built(&json!({"task": "brief me", "cron": "0 9 * * 1-5", "person": "sam"})).unwrap();
        assert_eq!(got.args, ["0 9 * * 1-5", "brief me"]);
        assert!(!got.core_only && got.id.is_none());
        assert!(!got.args.iter().any(|a| a.contains("sam")), "person is never taken from the request");
    }

    #[test]
    fn an_edit_carries_its_id_and_the_flags_in_order() {
        let got = built(&json!({
            "task": "t", "cron": "*/5 * * * *", "tz": "Australia/Sydney", "id": "news", "name": "News",
            "timeout": 600, "model": "sonnet", "effort": "high", "harness": "claude",
        }))
        .unwrap();
        assert_eq!(got.id.as_deref(), Some("news"));
        assert_eq!(
            got.args,
            [
                "*/5 * * * *",
                "t",
                "--tz",
                "Australia/Sydney",
                "--name",
                "News",
                "--timeout",
                "600",
                "-m",
                "sonnet",
                "-e",
                "high",
                "-H",
                "claude"
            ]
        );
        assert!(got.core_only);
    }

    #[test]
    fn a_draft_becomes_the_core_trigger_json() {
        let at = NOW + 3_600_000;
        let cases = [
            (
                json!({"kind": "cron", "calendarStyle": "daily", "hour": 8, "minute": 30, "zone": "Asia/Tokyo"}),
                json!({"type": "cron", "expr": "30 8 * * *", "tz": "Asia/Tokyo"}),
            ),
            (json!({"kind": "interval", "amount": "2", "unit": 3600}), json!({"type": "interval", "every": 7200})),
            (json!({"kind": "once", "at": at}), json!({"type": "once", "at": at})),
        ];
        for (draft, want) in cases {
            let got = built(&json!({"task": "t", "draft": draft})).unwrap();
            assert_eq!(got.args[0], "t");
            assert_eq!(got.args[1], "--trigger");
            assert_eq!(serde_json::from_str::<Value>(&got.args[2]).unwrap(), want);
            assert!(got.core_only);
        }
    }

    #[test]
    fn webhooks_many_triggers_and_the_past_are_refused() {
        let err = |b: Value| format!("{:#}", built(&b).unwrap_err());
        assert!(err(json!({"task": "t", "draft": {"kind": "webhook"}})).contains("later update"));
        let two = json!({"kind": "keep", "original": [{"type": "webhook"}, {"type": "interval", "seconds": 60}]});
        assert!(err(json!({"task": "t", "draft": two})).contains("one trigger"));
        let event = json!({"kind": "keep", "original": [{"type": "event", "source": "slack", "event": "x"}]});
        assert!(err(json!({"task": "t", "draft": event})).contains("later update"));
        assert!(err(json!({"task": "t", "draft": {"kind": "once", "at": NOW - 1}})).contains("future"));
        assert!(err(json!({"task": "t"})).contains("exactly one"));
        assert!(err(json!({"task": "t", "cron": "0 9 * * *", "draft": {"kind": "cron"}})).contains("exactly one"));
    }

    #[test]
    fn fields_are_checked() {
        let base = || json!({"task": "t", "cron": "0 9 * * *"});
        let bad = |k: &str, v: Value| {
            let mut b = base();
            b[k] = v;
            built(&b).is_err()
        };
        assert!(bad("id", json!("Bad Id")) && bad("id", json!("")) && bad("id", json!("a".repeat(65))));
        assert!(bad("model", json!("-x")) && bad("model", json!("two words")) && bad("effort", json!("")));
        assert!(bad("harness", json!("--json")));
        assert!(bad("name", json!("x".repeat(81))) && bad("name", json!("-n")));
        assert!(bad("timeout", json!(59)) && bad("timeout", json!(86401)) && bad("timeout", json!("60")));
        assert!(bad("task", json!("")) && bad("task", json!("x".repeat(4001))) && bad("task", json!("--json")));
        assert!(bad("cron", json!("not a cron")));
        assert!(built(&json!({"task": "t", "cron": "0 9 * * *", "tz": "Mars/Base"})).is_err());
    }

    #[test]
    fn the_gate_decides_what_a_save_may_ask() {
        assert!(check_gate(&Gate::Own, false).is_ok());
        assert!(format!("{:#}", check_gate(&Gate::Own, true).unwrap_err()).contains("plain cron"));
        assert!(check_gate(&Gate::Core, true).is_ok());
        assert!(check_gate(&Gate::Core, false).is_ok());
        assert!(format!("{:#}", check_gate(&Gate::Held("x".into()), false).unwrap_err()).contains("switching"));
    }
}
