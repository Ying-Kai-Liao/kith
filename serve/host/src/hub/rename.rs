//! The host follows the core's agent renames (design 2026-12-01-agent-rename, section 4): each `done` record of
//! `agents.renames` is applied to serve.db by `Store::apply_agent_rename`, in seq order, before the roster sync looks at
//! the agents. Called under the `hq_sync` lock.

use super::Hub;
use crate::agent::bot::Cmd;
use crate::agent::hq::HqAgent;
use crate::store::{Homes, Outcome, RenameRec};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// What a pass over the records did: the seq of each applied one, and whether one has to wait.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Followed {
    pub applied: Vec<i64>,
    /// A record that is still `moving`, a fresh bot busy with a turn, or a leftover secret card under a write: the next
    /// pass tries again.
    pub waiting: bool,
}

impl Hub {
    /// The records above this host's cursor, oldest first. None when the core can't be asked (no core, a refusal): a
    /// host without a core has no renames. Asked whatever side holds authority: the core records a rename either way,
    /// and a Mac still on kith-auth must follow it too.
    pub(crate) async fn renames_after_cursor(&self) -> Option<Vec<Value>> {
        #[cfg(test)]
        if let Some(pinned) = TEST_RENAMES.with(|p| p.borrow().clone()) {
            return Some(pinned);
        }
        let after = self.store.renames_seen();
        match crate::api::authority::owner_call("agents.renames", json!({ "after": after }), true).await {
            Ok(v) => v["renames"].as_array().cloned(),
            Err(error) => {
                tracing::debug!(error = format!("{error:#}"), "no agent renames read");
                None
            }
        }
    }

    /// Asks the core and applies what it has.
    pub(super) async fn follow_renames(self: &Arc<Self>, agents: &[HqAgent]) -> Result<Followed> {
        let Some(records) = self.renames_after_cursor().await else { return Ok(Followed::default()) };
        self.follow_records(&records, agents).await
    }

    /// Applies the `done` records among `records` in seq order, stopping at the first that has to wait (a later one could
    /// move the cursor past it).
    pub(crate) async fn follow_records(self: &Arc<Self>, records: &[Value], agents: &[HqAgent]) -> Result<Followed> {
        let mut sorted: Vec<&Value> = records.iter().collect();
        sorted.sort_by_key(|r| r["seq"].as_i64().unwrap_or(i64::MAX));
        let mut out = Followed::default();
        for v in sorted {
            let Some(rec) = RenameRec::done_from(v) else {
                // `moving` (or one this host can't read): nothing after it goes first.
                out.waiting = true;
                break;
            };
            let homes = homes_of(&rec, agents);
            let hub = self.clone();
            let outcome = {
                let rec = rec.clone();
                tokio::task::spawn_blocking(move || {
                    // Read before the apply takes the database: the closure runs inside it and must not ask the store.
                    let configs: std::collections::BTreeMap<String, _> = hub
                        .store
                        .bots()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|r| (r.config.id.clone(), r.config))
                        .collect();
                    let busy = |id: &str| configs.get(id).is_some_and(|c| !hub.working_lanes(c).is_empty());
                    hub.store.apply_agent_rename(&rec, homes.as_ref(), &busy)
                })
                .await??
            };
            match outcome {
                Outcome::Already => {}
                Outcome::Busy(bots) => {
                    tracing::info!(old = %rec.old, new = %rec.new, ?bots, "agent rename waits for a turn to end");
                    out.waiting = true;
                    break;
                }
                Outcome::Claimed(cards) => {
                    tracing::info!(old = %rec.old, new = %rec.new, ?cards, "agent rename waits for a key being written");
                    out.waiting = true;
                    break;
                }
                Outcome::Applied(done) => {
                    for line in done.lines(&rec.old, &rec.new) {
                        tracing::info!(seq = rec.seq, "{line}");
                    }
                    self.after_rename(&done).await;
                    out.applied.push(rec.seq);
                }
            }
        }
        Ok(out)
    }

    /// After the commit: the actors learn the new config, the warm processes of the moved bots end (they hold the old
    /// folder), and the apps see the rows.
    async fn after_rename(&self, done: &crate::store::Applied) {
        crate::cards::withdrawn(self, &done.withdrawn_cards);
        let touched: Vec<&String> = done
            .moved
            .iter()
            .map(|(id, _)| id)
            .chain(done.merged.iter().flat_map(|(fresh, into, _)| [fresh, into]))
            .chain(done.unhidden.iter())
            .collect();
        for id in touched {
            if let Ok(Some(row)) = self.store.bot(id) {
                let _ = self.send_cmd(id, Cmd::Reconfigure(Box::new(row.config)));
            }
            self.stop_idle_of(id).await;
            self.emit_bot(id);
        }
    }
}

#[cfg(test)]
mod tests;

// A test pins what the core answers to `agents.renames`; per thread, so the other tests' syncs don't see it.
#[cfg(test)]
thread_local! {
    static TEST_RENAMES: std::cell::RefCell<Option<Vec<Value>>> = const { std::cell::RefCell::new(None) };
}

/// The folder the renamed agent's bots go to, when the roster lists the new agent: the old one sat beside it.
fn homes_of(rec: &RenameRec, agents: &[HqAgent]) -> Option<Homes> {
    let new = Path::new(&agents.iter().find(|a| a.name == rec.new)?.home).to_owned();
    let old = new.with_file_name(&rec.old);
    Some(Homes { old, new })
}
