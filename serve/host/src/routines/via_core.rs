//! What the host does for its own routines while the core owns the schedules (`Gate::Core`): forward a delivery or a
//! "run now" to the core, and refuse edits. Host-routine code: it goes with the routines (P4b).
use super::hooks::{Headers, Refused};
use super::{Hub, LockExt, Result, Routines, Trigger, Value, bail, json};
use crate::core_front::Answer;
use crate::detached::switch::Gate;

impl Routines {
    /// Edits are the core's now.
    pub(super) fn refuse_edit(&self) -> Result<()> {
        match self.detached.gate() {
            Gate::Own => Ok(()),
            Gate::Core => bail!(
                "Routines are run by the Kith core now: their jobs file is the store, and a change made here would not reach it. Change it with `kith schedule` (add, pause, resume, rm)."
            ),
            Gate::Held(_) => bail!(
                "Routines are being moved to the Kith core and cannot be changed until that is settled (check `kith migrate status`)."
            ),
        }
    }

    /// The agent and the jobs the import made from this routine: `(job, takes deliveries)` in trigger order. None for a
    /// routine the host does not have, or one the import refused (no kith agent behind its bot).
    #[allow(clippy::type_complexity, reason = "(bot, agent, jobs) read once by two callers")]
    fn jobs_of(&self, hub: &Hub, id: &str) -> Option<(String, String, Vec<(String, bool)>)> {
        let r = self.state.locked().routines.iter().find(|r| r.id == id && !r.deleted).cloned()?;
        let agent: String = hub.store.bot(&r.bot_id).ok().flatten().filter(|b| !b.deleted)?.config.hq_agent?.into();
        let n = r.triggers.len();
        let jobs = r
            .triggers
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let job = if n == 1 { r.id.clone() } else { format!("{}-{}", r.id, i + 1) };
                (job, matches!(t, Trigger::Webhook | Trigger::Event { .. }))
            })
            .collect();
        Some((r.bot_id, agent, jobs))
    }

    /// A delivery while the core owns the schedules: handed over whole, the core decides. A routine with several
    /// delivery triggers has one job each; the first one that takes the delivery (or answers busy or paused) answers, and
    /// when none matches it is `ignored`, as for a routine with one trigger.
    pub(super) fn receive_via_core(
        &self,
        hub: &Hub,
        id: &str,
        headers: &Headers,
        body: &[u8],
    ) -> Result<Value, Refused> {
        let hooked: Vec<(String, String)> = match self.jobs_of(hub, id) {
            Some((_, agent, jobs)) => {
                jobs.into_iter().filter(|(_, hooked)| *hooked).map(|(job, _)| (agent.clone(), job)).collect()
            }
            None => Vec::new(),
        };
        if hooked.is_empty() {
            return Err(Refused::Unauthorized);
        }
        let Ok(text) = std::str::from_utf8(body) else {
            return Err(Refused::Invalid("event body must be text".into()));
        };
        let link = self.detached.link.locked().clone();
        for (agent, job) in hooked {
            let params = json!({"agent": agent, "id": job, "headers": headers, "body": text, "caller": "webhook"});
            let v = match link.host("schedule.fire", &params) {
                Answer::Done(v) => v,
                Answer::Refused(why) => return Err(Refused::Invalid(why)),
                Answer::Down { why, .. } => {
                    // The reason carries no header or body: only the core's words about its own state.
                    tracing::warn!(why, "routines: a webhook delivery could not reach the core");
                    return Err(Refused::Held);
                }
            };
            let reason = || v["reason"].as_str().unwrap_or("refused").to_owned();
            match v["outcome"].as_str().unwrap_or_default() {
                "ignored" => {}
                "ping" => return Ok(json!({"ping": true})),
                "busy" | "stale" | "unavailable" => return Err(Refused::Busy),
                "paused" => return Err(Refused::Paused),
                "refused" => {
                    return Err(match v["code"].as_str().unwrap_or_default() {
                        "unauthorized" => Refused::Unauthorized,
                        "paused" => Refused::Paused,
                        "not-here" => Refused::NotHere,
                        _ => Refused::Invalid(reason()),
                    });
                }
                _ => return Ok(v),
            }
        }
        Ok(json!({"ignored": "event does not match this routine"}))
    }

    /// "Run now" while the core owns the schedules: the routine's first job, through the same fire as a tick.
    pub(super) fn run_now_via_core(&self, hub: &Hub, bot: &str, id: &str) -> Result<Value> {
        let Some((owner, agent, jobs)) = self.jobs_of(hub, id).filter(|(owner, ..)| owner == bot) else {
            bail!("routine not found");
        };
        let Some((job, _)) = jobs.first() else { bail!("routine not found") };
        let key = format!("host-{}", uuid::Uuid::new_v4().simple());
        let link = self.detached.link.locked().clone();
        match link.owner("schedule.runNow", &json!({"agent": agent, "id": job, "key": key})) {
            Answer::Done(v) => match v["outcome"].as_str().unwrap_or_default() {
                "fired" => {
                    Ok(json!({"run": {"id": key, "routineId": id, "botId": owner, "status": "pending"}, "core": v}))
                }
                "busy" => bail!(Refused::Busy),
                // The core could not read what the fire needed (nothing ran): not an active run, so it must not say so.
                "unavailable" => bail!("the core is busy; the routine was not started, try again in a moment"),
                other => bail!("the core did not start the routine ({other})"),
            },
            Answer::Refused(why) => bail!("the core refused to run the routine: {why}"),
            Answer::Down { why, .. } => bail!("Kith's core isn't answering ({why}); the routine was not started"),
        }
    }

    /// The test-run entry both the app and the agent's tool come through.
    pub fn run_now(&self, hub: &Hub, bot: &str, id: &str) -> Result<Value> {
        match self.detached.gate() {
            Gate::Own => self.enqueue(&hub.store, bot, id, json!({"source": "test"}), None, true),
            Gate::Core => self.run_now_via_core(hub, bot, id),
            Gate::Held(_) => self.refuse_edit().map(|()| Value::Null),
        }
    }
}
