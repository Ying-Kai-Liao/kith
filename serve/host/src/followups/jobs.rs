//! The way to the core's jobs (`schedule.jobs`, `schedule.put`, `schedule.drop`), behind a trait so tests stand in for it.
//! Every call blocks (a socket to the core): callers run on a blocking thread.

use crate::core_front::{Answer, call_owner, process_folders};
use serde_json::{Value, json};

pub trait Jobs: Send + Sync {
    /// Whether the core owns the schedules (the gate); without it no follow-up can be set.
    fn on(&self) -> bool;
    /// `agent`'s jobs as `schedule.jobs` shows them. `Ok(None)`: the agents folder is not mounted, nothing is known (a job
    /// is not "gone"). `Err`: the core did not answer.
    fn list(&self, agent: &str) -> Result<Option<Vec<Value>>, String>;
    /// The harness `agent`'s own file names; `None` when it can't be read.
    fn harness(&self, _agent: &str) -> Option<String> {
        None
    }
    /// `schedule.put` with `params` (the agent is added). A job of the same id is replaced whole.
    fn put(&self, agent: &str, params: &Value) -> Result<(), String>;
    /// `schedule.drop`; a job that is not there is dropped already.
    fn drop_job(&self, agent: &str, id: &str) -> Result<(), String>;
}

pub struct CoreJobs {
    on: bool,
}

impl CoreJobs {
    /// The real thing, with the gate as the hub knows it now.
    pub fn new(hub: &crate::hub::Hub) -> Self {
        Self { on: matches!(hub.routines.detached.gate(), crate::detached::switch::Gate::Core) }
    }
}

fn said(a: Answer) -> Result<Value, String> {
    match a {
        Answer::Done(v) => Ok(v),
        Answer::Refused(why) | Answer::Down { why, .. } => Err(why),
    }
}

impl Jobs for CoreJobs {
    fn on(&self) -> bool {
        self.on
    }

    fn list(&self, agent: &str) -> Result<Option<Vec<Value>>, String> {
        let v = said(call_owner(&process_folders(), "schedule.jobs", &json!({"agent": agent}), true))?;
        if v["mounted"] == false {
            return Ok(None);
        }
        Ok(Some(v["jobs"].as_array().cloned().unwrap_or_default()))
    }

    fn harness(&self, agent: &str) -> Option<String> {
        crate::kernel::harness_of_agent(agent)
    }

    fn put(&self, agent: &str, params: &Value) -> Result<(), String> {
        let mut p = params.clone();
        p["agent"] = json!(agent);
        said(call_owner(&process_folders(), "schedule.put", &p, false)).map(|_| ())
    }

    fn drop_job(&self, agent: &str, id: &str) -> Result<(), String> {
        match said(call_owner(&process_folders(), "schedule.drop", &json!({"agent": agent, "id": id}), false)) {
            Err(why) if why.contains("has no job") => Ok(()),
            other => other.map(|_| ()),
        }
    }
}
