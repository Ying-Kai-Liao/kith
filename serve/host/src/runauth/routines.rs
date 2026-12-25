//! `routineAdd`, `routines` and `routineRemove`: the owner run's routine tools, for a run with no `owner.sock` of its own (an
//! owner's Codex lane: `kith schedule add` cannot reach the core from its box). A guest's token never comes here: the same three
//! methods from a guest are `person_routines.rs`, which names the person to the core on every call.
//!
//! Built as `followups.rs` is: an owner token only, no room exception, refused when the token names a room, and the agent
//! comes from the token, never the request (an `agent` field is not read). Not on the member or bot method lists, and no device
//! method calls them. The write goes through the same `Jobs` the follow-ups use (`schedule.put`, `schedule.jobs`,
//! `schedule.drop`), so the core judges the shape again.
//!
//! `{"token", "method": "routineAdd", "task", "cron"? + "tz"? | "every"? (seconds) | "at"? (ms or RFC 3339), "id"?, "name"?,
//! "timeout"?}` answers `{"ok": true, "id", "replaced"}` or `{"ok": false, "reason": "not-owner"|"room"|"schedules-off"|
//! "bad-input"|"past"|"too-often"|"cap"|"followup", "detail"}`. `routines` answers `{"ok": true, "routines": [...]}` and
//! `routineRemove` (`"id"`) `{"ok": true}` or `{"ok": false, "reason": "not-found"|"not-yours"|"followup"|...}`.
//!
//! Only a cron, an interval of five minutes or more, or a one-time trigger: no webhook, no event, and never a person, harness,
//! model or effort (the job runs as the agent's own default). A made job's id is `rt-<slug>`. A `fu-*` job is the follow-ups' and
//! is neither listed, replaced nor removed here. A run answering the owner (their app message or terminal; not a job's run,
//! even a job the owner made) may remove any of the agent's other jobs; every other run (a schedule, a `kith ask`, a wake)
//! only the `rt-*` ones, and may keep at most [`UNATTENDED_MAX`] of them.

use super::followups::time;
use super::{Response, RunIdentity, TokenScope};
use crate::followups::{CoreJobs, Who, jobs::Jobs, source::origin, task_hash};
use crate::hub::Hub;
use crate::store::Store;
use kith_kernel::schedule::{Trigger, Zone};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The longest text of a request, in bytes (a routine's task).
const TEXT_MAX: usize = 16 * 1024;
/// The shortest gap between two fires a tool-made routine may have, in seconds.
pub(super) const MIN_GAP_SECS: u64 = 300;
/// How many `rt-*` jobs one agent may keep when the run making them is not answering the owner: a loop that sets routines
/// forever stops here.
pub(super) const UNATTENDED_MAX: usize = 20;
/// The most characters of a job's name.
const NAME_MAX: usize = 200;
/// The longest a run may take, in seconds (the core's limit).
const TIMEOUT_MAX: u64 = 86_400;
/// Prefix of the ids these tools make.
const PREFIX: &str = "rt-";
/// The follow-ups' job ids: theirs alone.
const FOLLOW_UP_PREFIX: &str = "fu-";

/// One lock around an add's count and write, so two runs racing cannot pass the guard together.
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    Add(Box<AddArgs>),
    List,
    Remove(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct AddArgs {
    pub task: String,
    pub when: When,
    pub id: Option<String>,
    pub name: Option<String>,
    pub timeout: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum When {
    Cron { expr: String, tz: Option<String> },
    Every(u64),
    At(i64),
}

pub fn is_routine_method(m: &str) -> bool {
    matches!(m, "routineAdd" | "routines" | "routineRemove")
}

pub(super) fn refusal(reason: &str, detail: &str) -> Value {
    json!({"ok": false, "reason": reason, "detail": detail})
}

/// Checks a routine request line. Every refusal is `{ok: false, reason, detail}`, as the follow-ups'.
pub fn parse(method: &str, req: &Value, identity: &RunIdentity) -> Result<Call, Response> {
    let refuse = |reason: &str, detail: &str| Response::Line(refusal(reason, detail));
    if identity.scope != TokenScope::OwnerAsk {
        return Err(refuse("not-owner", "only the owner's own agent can change its routines"));
    }
    if identity.room.is_some() {
        return Err(refuse("room", "a routine can't be changed from a group room"));
    }
    args(method, req)
}

/// The request's arguments, for whoever asks (the owner's run here, a guest's in `person_routines.rs`): nothing here reads who.
pub(super) fn args(method: &str, req: &Value) -> Result<Call, Response> {
    let refuse = |reason: &str, detail: &str| Response::Line(refusal(reason, detail));
    let bad = || refuse("bad-input", "the request is missing something or has the wrong type");
    let text = |k: &str, max: usize| -> Result<Option<String>, Response> {
        match &req[k] {
            Value::Null => Ok(None),
            Value::String(s) if s.len() <= max => Ok(Some(s.clone())),
            _ => Err(bad()),
        }
    };
    match method {
        "routines" => Ok(Call::List),
        "routineRemove" => Ok(Call::Remove(text("id", 128)?.filter(|i| !i.is_empty()).ok_or_else(bad)?)),
        _ => {
            let when = match (&req["cron"], &req["every"], &req["at"]) {
                (Value::String(c), Value::Null, Value::Null) if c.len() <= 200 => {
                    When::Cron { expr: c.clone(), tz: text("tz", 64)? }
                }
                (Value::Null, Value::Number(n), Value::Null) => When::Every(n.as_u64().ok_or_else(bad)?),
                (Value::Null, Value::Null, at) if !at.is_null() => When::At(time(at).ok_or_else(bad)?),
                _ => return Err(refuse("bad-input", "give exactly one of cron, every (seconds) or at")),
            };
            if !req["tz"].is_null() && !matches!(when, When::Cron { .. }) {
                return Err(refuse("bad-input", "tz goes with cron"));
            }
            let timeout = match &req["timeout"] {
                Value::Null => None,
                v => Some(v.as_u64().filter(|t| (1..=TIMEOUT_MAX).contains(t)).ok_or_else(bad)?),
            };
            let name = text("name", 4 * NAME_MAX)?.filter(|n| !n.is_empty());
            if name.as_ref().is_some_and(|n| n.chars().count() > NAME_MAX) {
                return Err(bad());
            }
            Ok(Call::Add(Box::new(AddArgs {
                task: text("task", TEXT_MAX)?.filter(|t| !t.trim().is_empty()).ok_or_else(bad)?,
                when,
                id: text("id", 128)?.filter(|i| !i.is_empty()),
                name,
                timeout,
            })))
        }
    }
}

/// Answers one routine call for the run `identity` stands for. Blocking work (the core, the store) runs off the workers.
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
        run(&hub.store, &CoreJobs::new(&hub), &who, call, crate::store::now_ms())
    })
    .await;
    done.unwrap_or_else(|_| refusal("bad-input", "the routine call failed"))
}

/// The slug of an id or name: lowercase letters and digits, single dashes, at most 40 characters.
pub(super) fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.truncate(40);
    out.trim_end_matches('-').to_owned()
}

/// The trigger of a request, checked the way the core checks it, and the tool's own floor on how often it fires.
pub(super) fn trigger(when: &When, now: i64) -> Result<Trigger, Value> {
    let bad = |why: String| refusal("bad-input", &why);
    let too_often = || refusal("too-often", "a routine runs at most every 5 minutes");
    let t = match when {
        When::Cron { expr, tz } => {
            let tz = match tz.as_deref() {
                None => Zone::Local,
                Some(z) => Zone::parse(z).map_err(|e| bad(e.0))?,
            };
            Trigger::Cron { expr: expr.clone(), tz }
        }
        When::Every(secs) => Trigger::Interval { every: *secs },
        When::At(at) => Trigger::Once { at: *at },
    };
    t.validate().map_err(|e| bad(e.0))?;
    match &t {
        Trigger::Once { at } if *at <= now => {
            return Err(refusal("past", "that time is already past; pick a time ahead"));
        }
        Trigger::Interval { every } if *every < MIN_GAP_SECS => return Err(too_often()),
        Trigger::Cron { expr, .. } => {
            // The next few fires: a cron like `*/2 * * * *` is an interval of two minutes in another spelling.
            let floor = i64::try_from(MIN_GAP_SECS * 1000).unwrap_or(i64::MAX);
            let (mut at, mut seen) = (now, 0);
            while seen < 8 {
                let Some(next) = t.next_after(at) else { break };
                if seen > 0 && next - at < floor {
                    return Err(too_often());
                }
                (at, seen) = (next, seen + 1);
            }
            if seen == 0 {
                return Err(bad(format!("the cron {expr:?} never fires")));
            }
        }
        _ => {}
    }
    Ok(t)
}

/// The routine tools' answer, with the jobs and the store behind them as arguments (tests stand in for the core).
pub fn run(store: &Store, jobs: &dyn Jobs, who: &Who<'_>, call: Call, now: i64) -> Value {
    if !who.owner {
        return refusal("not-owner", "only the owner's own agent can change its routines");
    }
    if who.room {
        return refusal("room", "a routine can't be changed from a group room");
    }
    if !jobs.on() {
        return refusal("schedules-off", "schedules aren't running on this Mac yet");
    }
    let listed = match jobs.list(who.agent) {
        Ok(Some(list)) => list,
        Ok(None) => return refusal("schedules-off", "the agents folder isn't mounted"),
        Err(why) => return refusal("schedules-off", &format!("the schedules didn't answer: {why}")),
    };
    let id_of = |j: &Value| j["id"].as_str().unwrap_or_default().to_owned();
    match call {
        Call::List => json!({"ok": true, "routines": listed.iter()
            .filter(|j| !id_of(j).starts_with(FOLLOW_UP_PREFIX))
            .map(|j| json!({
                "id": j["id"], "name": j["name"],
                "schedule": if j["cron"].is_null() { j["trigger"].clone() } else { j["cron"].clone() },
                "next": j["next"], "paused": j["paused"],
                "madeByTool": id_of(j).starts_with(PREFIX),
            })).collect::<Vec<_>>()}),
        Call::Add(a) => {
            if a.id.as_deref().is_some_and(|i| i.starts_with(FOLLOW_UP_PREFIX)) {
                return refusal("followup", "fu- ids are the follow-ups'; use the follow-up tools");
            }
            let t = match trigger(&a.when, now) {
                Ok(t) => t,
                Err(refused) => return refused,
            };
            let named = a.id.as_deref().map(|i| slug(i.trim_start_matches(PREFIX))).filter(|s| !s.is_empty());
            let slug = named
                .or_else(|| a.name.as_deref().map(slug).filter(|s| !s.is_empty()))
                .or_else(|| Some(slug(&a.task)).filter(|s| !s.is_empty()))
                .unwrap_or_else(|| task_hash(&a.task)[..12].to_owned());
            let id = format!("{PREFIX}{slug}");
            let _lock = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let replaced = listed.iter().any(|j| id_of(j) == id);
            // A run that isn't answering the owner may not grow the list without end; the owner's own asking has no limit.
            let made = listed.iter().filter(|j| id_of(j).starts_with(PREFIX) && id_of(j) != id).count();
            if made >= UNATTENDED_MAX && !answering_owner(store, jobs, who) {
                return refusal(
                    "cap",
                    "this agent already has the most routines a run of its own may keep; remove one first",
                );
            }
            let name = a.name.clone().unwrap_or_else(|| a.task.chars().take(60).collect());
            let mut put = json!({"id": id, "task": a.task, "name": name});
            match &a.when {
                When::Cron { expr, tz } => {
                    put["cron"] = json!(expr);
                    if let Some(tz) = tz {
                        put["tz"] = json!(tz);
                    }
                }
                _ => put["trigger"] = serde_json::to_value(&t).unwrap_or(Value::Null),
            }
            if let Some(s) = a.timeout {
                put["timeout"] = json!(s);
            }
            match jobs.put(who.agent, &put) {
                Ok(()) => json!({"ok": true, "id": id, "replaced": replaced}),
                Err(why) => refusal("schedules-off", &format!("the routine wasn't written: {why}")),
            }
        }
        Call::Remove(id) => {
            if id.starts_with(FOLLOW_UP_PREFIX) {
                return refusal("followup", "fu- jobs are the follow-ups'; cancel one with the follow-up tools");
            }
            if !listed.iter().any(|j| id_of(j) == id) {
                return refusal("not-found", "this agent has no routine with that id");
            }
            if !id.starts_with(PREFIX) && !answering_owner(store, jobs, who) {
                return refusal("not-yours", "the owner made that routine; only they can remove it");
            }
            match jobs.drop_job(who.agent, &id) {
                Ok(()) => json!({"ok": true}),
                Err(why) => refusal("schedules-off", &format!("the routine wasn't removed: {why}")),
            }
        }
    }
}

/// Whether the run is answering the owner (their message, or a terminal they sit at). A run of a job, even one the owner made,
/// is unattended: nobody is there to say what to change.
fn answering_owner(store: &Store, jobs: &dyn Jobs, who: &Who<'_>) -> bool {
    origin(store, jobs, who).is_ok_and(|o| o.owner_requested && o.kind != "routine")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::store::{EntryKind, Lane};
    use std::collections::HashMap;

    const NOW: i64 = 1_800_000_000_000;
    const AGENT_RUN: &str = "run:o:abc-codex-session";
    const APP_RUN: &str = "run:o:acp:b:";

    #[derive(Default)]
    struct Fake {
        off: bool,
        jobs: Mutex<HashMap<String, Vec<Value>>>,
        /// The agent each put and drop was addressed to.
        agents: Mutex<Vec<String>>,
    }

    impl Fake {
        fn with(jobs: &[(&str, Value)]) -> Self {
            let f = Self::default();
            for (agent, job) in jobs {
                f.jobs.lock().unwrap().entry((*agent).to_owned()).or_default().push(job.clone());
            }
            f
        }

        fn ids(&self, agent: &str) -> Vec<String> {
            let all = self.jobs.lock().unwrap();
            all.get(agent).map_or(vec![], |j| j.iter().map(|j| j["id"].as_str().unwrap().into()).collect())
        }
    }

    impl Jobs for Fake {
        fn on(&self) -> bool {
            !self.off
        }
        fn list(&self, agent: &str) -> Result<Option<Vec<Value>>, String> {
            Ok(Some(self.jobs.lock().unwrap().get(agent).cloned().unwrap_or_default()))
        }
        fn put(&self, agent: &str, params: &Value) -> Result<(), String> {
            self.agents.lock().unwrap().push(agent.to_owned());
            let mut all = self.jobs.lock().unwrap();
            let list = all.entry(agent.to_owned()).or_default();
            list.retain(|j| j["id"] != params["id"]);
            list.push(params.clone());
            Ok(())
        }
        fn drop_job(&self, agent: &str, id: &str) -> Result<(), String> {
            self.agents.lock().unwrap().push(agent.to_owned());
            if let Some(l) = self.jobs.lock().unwrap().get_mut(agent) {
                l.retain(|j| j["id"] != id);
            }
            Ok(())
        }
    }

    fn store() -> Store {
        let s = Store::open(std::path::Path::new(":memory:")).unwrap();
        s.exec_for_test(
            r#"INSERT INTO bots(id, rev, config) VALUES('b', 1, '{"id":"b","name":"b","backend":"codex","cwd":"/"}');"#,
        );
        s
    }

    fn who(session: &str) -> Who<'_> {
        Who {
            agent: "personal",
            run_id: "r1",
            session,
            interactive: false,
            schedule: None,
            owner_channel: false,
            owner: true,
            room: false,
        }
    }

    fn add(task: &str, when: When) -> Call {
        Call::Add(Box::new(AddArgs { task: task.into(), when, id: None, name: None, timeout: None }))
    }

    fn add_as(id: &str, task: &str, when: When) -> Call {
        Call::Add(Box::new(AddArgs { task: task.into(), when, id: Some(id.into()), name: None, timeout: None }))
    }

    fn daily() -> When {
        When::Cron { expr: "0 8 * * *".into(), tz: Some("Australia/Sydney".into()) }
    }

    fn reason(v: &Value) -> &str {
        assert_eq!(v["ok"], false, "{v}");
        v["reason"].as_str().unwrap()
    }

    /// The app chat's turn answering a message the owner just wrote.
    fn owner_asks(s: &Store) {
        s.insert_entry(&Lane::main("b"), EntryKind::User, 1, &json!({"text": "make me a routine"})).unwrap();
    }

    fn kai_job() -> (&'static str, Value) {
        ("personal", json!({"id": "morning-news", "cron": "0 7 * * *", "task": "news"}))
    }

    #[test]
    fn an_add_is_the_tokens_agent_and_writes_only_the_tools_own_fields() {
        let (s, jobs) = (store(), Fake::default());
        let mut call = add("read the news", daily());
        let Call::Add(a) = &mut call else { unreachable!() };
        a.name = Some("News".into());
        a.timeout = Some(600);
        let out = run(&s, &jobs, &who(AGENT_RUN), call, NOW);
        assert_eq!(out["id"], "rt-news");
        assert_eq!((out["ok"].clone(), out["replaced"].clone()), (json!(true), json!(false)));
        assert_eq!(*jobs.agents.lock().unwrap(), ["personal"]);
        assert_eq!(
            jobs.jobs.lock().unwrap()["personal"][0],
            json!({"id": "rt-news", "task": "read the news", "name": "News", "cron": "0 8 * * *",
                   "tz": "Australia/Sydney", "timeout": 600})
        );
        // The same id again replaces it, once.
        for _ in 0..2 {
            let out = run(&s, &jobs, &who(AGENT_RUN), add_as("rt-news", "changed", daily()), NOW);
            assert_eq!(out["replaced"], true);
        }
        assert_eq!(jobs.ids("personal"), ["rt-news"]);
    }

    #[test]
    fn a_follow_up_id_is_refused_and_hidden() {
        let fu = ("personal", json!({"id": "fu-abc", "trigger": {"type": "once", "at": 1}}));
        let (s, jobs) = (store(), Fake::with(&[kai_job(), fu]));
        assert_eq!(reason(&run(&s, &jobs, &who(AGENT_RUN), add_as("fu-abc", "t", daily()), NOW)), "followup");
        owner_asks(&s);
        let gone = run(&s, &jobs, &who(APP_RUN), Call::Remove("fu-abc".into()), NOW);
        assert_eq!(reason(&gone), "followup");
        assert!(jobs.ids("personal").contains(&"fu-abc".to_owned()));
        let listed = run(&s, &jobs, &who(APP_RUN), Call::List, NOW);
        let ids: Vec<_> = listed["routines"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["morning-news"]);
        assert_eq!(listed["routines"][0]["madeByTool"], false);
    }

    #[test]
    fn a_run_not_answering_the_owner_changes_only_what_a_tool_made() {
        let mine = ("personal", json!({"id": "rt-mine", "cron": "0 9 * * *", "task": "x"}));
        let (s, jobs) = (store(), Fake::with(&[kai_job(), mine]));
        // A scheduled run, a `kith ask` and a wake have no owner message behind them.
        let gone = run(&s, &jobs, &who(AGENT_RUN), Call::Remove("morning-news".into()), NOW);
        assert_eq!(reason(&gone), "not-yours");
        assert_eq!(run(&s, &jobs, &who(AGENT_RUN), Call::Remove("rt-mine".into()), NOW)["ok"], true);
        assert_eq!(reason(&run(&s, &jobs, &who(AGENT_RUN), Call::Remove("rt-mine".into()), NOW)), "not-found");
        assert_eq!(jobs.ids("personal"), ["morning-news"]);
        // A turn answering the owner's own message may remove the owner's routine.
        owner_asks(&s);
        assert_eq!(run(&s, &jobs, &who(APP_RUN), Call::Remove("morning-news".into()), NOW)["ok"], true);
        assert_eq!(jobs.ids("personal"), Vec::<String>::new());
    }

    #[test]
    fn an_interactive_terminal_session_counts_as_the_owner_asking() {
        let (s, jobs) = (store(), Fake::with(&[kai_job()]));
        let terminal = Who { interactive: true, ..who("run:o:continue:/x") };
        assert_eq!(run(&s, &jobs, &terminal, Call::Remove("morning-news".into()), NOW)["ok"], true);
    }

    #[test]
    fn a_run_not_answering_the_owner_keeps_at_most_twenty() {
        let existing: Vec<_> = (0..20)
            .map(|i| ("personal", json!({"id": format!("rt-j{i}"), "cron": "0 9 * * *", "task": "x"})))
            .collect();
        let (s, jobs) = (store(), Fake::with(&existing));
        assert_eq!(reason(&run(&s, &jobs, &who(AGENT_RUN), add("one more", daily()), NOW)), "cap");
        // Replacing one of the twenty is not a twenty-first.
        assert_eq!(run(&s, &jobs, &who(AGENT_RUN), add_as("j3", "replaced", daily()), NOW)["replaced"], true);
        // Answering the owner has no limit.
        owner_asks(&s);
        assert_eq!(run(&s, &jobs, &who(APP_RUN), add("and another", daily()), NOW)["ok"], true);
        assert_eq!(jobs.ids("personal").len(), 21);
    }

    #[test]
    fn the_schedule_must_be_one_the_tool_may_make() {
        let (s, jobs) = (store(), Fake::default());
        let w = who(AGENT_RUN);
        for (when, why) in [
            (When::Every(60), "too-often"),
            (When::Cron { expr: "*/2 * * * *".into(), tz: None }, "too-often"),
            (When::Cron { expr: "* * * * *".into(), tz: None }, "too-often"),
            (When::At(NOW - 1), "past"),
            (When::Cron { expr: "not a cron".into(), tz: None }, "bad-input"),
            (When::Cron { expr: "0 8 * * *".into(), tz: Some("Mars/Base".into()) }, "bad-input"),
        ] {
            assert_eq!(reason(&run(&s, &jobs, &w, add("t", when), NOW)), why);
        }
        for (n, when) in [When::Every(300), When::At(NOW + 60_000), When::Cron { expr: "*/5 * * * *".into(), tz: None }]
            .into_iter()
            .enumerate()
        {
            assert_eq!(run(&s, &jobs, &w, add_as(&format!("a{n}"), "t", when), NOW)["ok"], true);
        }
        let put = &jobs.jobs.lock().unwrap()["personal"];
        assert!(put.iter().all(|j| ["person", "harness", "model", "effort"].iter().all(|k| j.get(k).is_none())));
    }

    #[test]
    fn schedules_off_a_room_and_a_guest_are_refused() {
        let (s, jobs) = (store(), Fake { off: true, ..Fake::default() });
        assert_eq!(reason(&run(&s, &jobs, &who(AGENT_RUN), Call::List, NOW)), "schedules-off");
        let room = Who { room: true, ..who(AGENT_RUN) };
        assert_eq!(reason(&run(&s, &Fake::default(), &room, Call::List, NOW)), "room");
        let guest = Who { owner: false, ..who(AGENT_RUN) };
        assert_eq!(reason(&run(&s, &Fake::default(), &guest, Call::List, NOW)), "not-owner");
    }
}
