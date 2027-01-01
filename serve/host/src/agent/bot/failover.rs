//! A turn whose account ran out of usage goes on with the next account of the agent's chain (see `agent::backups`:
//! the kernel's accounts for it, `kith <agent> --accounts-json`). Only an hq agent has a chain; a turn is never moved
//! while it runs, only started again from the top when it ended on a usage limit, and at most once per entry.

use super::{Actor, Done, Seg};
use crate::agent::acp::{self, Depleted};
use crate::agent::backups::{Backups, MAX_MOVES, OutText, Pick, RATE_LIMIT};
use crate::store::{Entry, EntryKind};
use tokio::sync::mpsc;

/// How many of the latest messages a backup's new session is told.
const PREFACE_MESSAGES: usize = 6;
const PREFACE_QUOTE: usize = 800;
/// Said when the account ran out of usage after the turn had started acting.
pub(super) const PART_WAY: &str = "This account ran out of usage part-way through, so the work may be half done. Your next message continues on another account.";
/// What a guest, a room or a group chat reads for [`PART_WAY`]: no account wording, and not "out of usage, try later", which
/// would be false (the next message runs now).
pub(super) const PART_WAY_PERSON: &str =
    "The agent ran out of usage part-way through, so the work may be half done. Send a message to have it carry on.";

impl Actor {
    /// Whether `done` is the end of a turn that ran out of usage, and when the limit lifts if the agent said. From the
    /// adapter's error category or its `rejected` rate-limit update, never from words in a message.
    fn depletion(&self, done: &Done) -> Option<Depleted> {
        let seen = self.limit_seen.as_ref();
        match done {
            // A bare `rate_limit` error is a throttle: only a rejection seen in this turn (or Codex's own category) is
            // a spent plan.
            Err(e) => acp::depleted(e)
                .map(|d| Depleted { resets_at: d.resets_at.or(seen.and_then(|s| s.resets_at)) })
                .or(seen.copied()),
            // A rejected limit that still ended the turn with an answer is not one that stopped it.
            Ok(_) if self.last_text.is_none() => seen.copied(),
            Ok(_) => None,
        }
    }

    /// Whether `done` failed on a provider throttle (Claude's `rate_limit` with no rejected limit): the account still has
    /// usage, nothing is marked out and the turn does not move.
    pub(super) fn throttle(&self, done: &Done) -> bool {
        self.limit_seen.is_none() && done.as_ref().err().is_some_and(acp::throttled)
    }

    /// Takes a turn that ended out of usage to the next entry. Whether it did (the turn then runs on, and the caller
    /// leaves it alone); otherwise the turn finishes as it always did.
    pub(super) async fn failover(&mut self, done: &Done, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        if self.stop_requested || self.turn.is_none() {
            return false;
        }
        let Some(Depleted { resets_at }) = self.depletion(done) else { return false };
        let Some(agent) = self.cfg.hq_agent.clone() else { return false };
        // No chain, no change: the turn fails with the agent's own error, as it does without backups.
        let chain = match self.hub.backups.known_chain(&agent) {
            Some(chain) => chain,
            // The chain is only fetched on this path when nothing was out before: the turn that just failed is the
            // first to need it.
            None => super::hq::fetch_chain(&self.hub, &agent).await,
        };
        // A guest of an agent whose engine can't serve guests ran on Claude Code, not on any entry of the chain: no entry
        // ran out, and none of them would run the turn either (see `Backups::guest_switched`).
        if chain.len() < 2 || (self.cfg.person.is_some() && Backups::guest_switched(&chain)) {
            return false;
        }
        let failed =
            self.serving.clone().unwrap_or_else(|| Backups::primary(&chain).map_or_else(String::new, |e| e.id.clone()));
        self.hub.backups.mark_out(&failed, resets_at, RATE_LIMIT);
        self.turn_tried.insert(failed.clone());
        // What the attempt already did can't be done twice: the entry is out for the next turn, this one ends here.
        if self.attempt_effects {
            tracing::info!(bot = %self.cfg.id, entry = %failed, "turn ran out of usage after acting; not repeating it");
            // Said plainly, with no account names: the work may be half done, and the next message goes on elsewhere (only
            // when another account can really start; otherwise the out-of-usage text says who is back when).
            self.exhausted = Some(match self.hub.backups.pick(&agent, &chain, &self.turn_tried) {
                Pick::AllOut(outs) => self.hub.backups.all_out_text(&outs),
                Pick::Primary | Pick::Backup(_) => OutText::with_person(PART_WAY, PART_WAY_PERSON),
            });
            return false;
        }
        let Some((text, hidden)) = self.turn_prompt.clone() else { return false };
        // A turn that resumes after a restart has nothing of its own to send again.
        if hidden || self.turn_tried.len() > MAX_MOVES {
            return false;
        }
        match self.hub.backups.pick(&agent, &chain, &self.turn_tried) {
            Pick::AllOut(outs) => {
                self.exhausted = Some(self.hub.backups.all_out_text(&outs));
                return false;
            }
            Pick::Primary | Pick::Backup(_) => {}
        }
        tracing::info!(bot = %self.cfg.id, entry = %failed, "turn ran out of usage; moving to the next account");
        // Writer mode: the end says `exit {out_of_usage}` and the old turn is cancelled (`writer_turn::cancel_reason`); the claim
        // again (below, through `begin_prompt`: the account's process, then `begin`) is a new turn on the backup's session, which is
        // not the old turn's conversation. Every case above that does not move the turn ends `Done`. The lock is back before the
        // process of the next account starts (the old one stops with its lock).
        if self.writer.run.is_some() {
            self.writer.end = Some(super::writer::Rel::OutOfUsage);
            self.release_turn_claim();
            self.writer_settle_end().await;
        }
        self.drop_attempt();
        // The refusal was no sign and nothing was done: the next account's prompt is a first write again.
        self.rec_back();
        self.reuse_prompt = true;
        self.limit_seen = None;
        self.attempt_effects = false;
        self.hub.set_runtime(&self.rt, |r| r.activity = "Switching account…".into());
        let lane = self.lane.clone();
        if let Err(e) = self.begin_prompt(&lane, &text, false, done_tx).await {
            self.start_failed(&e);
        }
        true
    }

    /// What the failed attempt left open: its text, its tool calls and its questions. The entries stay in the chat as
    /// the account wrote them.
    fn drop_attempt(&mut self) {
        self.files.cancel();
        self.flush(true);
        self.seg = Seg::None;
        self.parked_prompts.clear();
        for (id, _) in self.perms.drain().collect::<Vec<_>>() {
            crate::cards::withdraw_entry(&self.hub, &id);
            if let Some(mut e) = self.hub.store.entry(&id) {
                e.data["status"] = "expired".into();
                self.hub.set_entry(&id, &e.data);
            }
        }
        for entry_id in std::mem::take(&mut self.tools).into_values() {
            if let Some(mut e) = self.hub.store.entry(&entry_id)
                && matches!(e.data["status"].as_str(), Some("pending" | "in_progress"))
            {
                e.data["status"] = "failed".into();
                self.hub.set_entry(&entry_id, &e.data);
            }
        }
        self.end_plan_card();
        self.plan_entry = None;
        self.plan_card = None;
        self.last_text = None;
        self.exit_tail = None;
    }

    /// The lines of this lane a preface may quote, in the reading rules of where they were said: in a room, only what this
    /// turn may read under its own basis (`room_input::readable`, as the turn's own prompt is made), named as the room's
    /// history names them. `None` is no preface at all: a room turn with no basis, a room that cannot be read.
    fn lane_lines(&self, entries: impl Fn(&[Entry]) -> Vec<Entry>) -> Option<Vec<String>> {
        let store = &self.hub.store;
        let all = store.messages_after(&self.lane, 0, 40).ok()?;
        let room = match store.bot(&self.lane.chat).ok()? {
            Some(row) if row.config.is_group() => Some(row.config),
            _ => None,
        };
        // A turn of a room the lane belongs to has a basis from its start; one without it reads nothing.
        if room.is_none() && self.active_group.is_none() {
            let plain = entries(&all);
            return Some(self.quote(&plain, plain_line));
        }
        let (room, basis) = (room?, self.turn_basis.as_ref()?);
        // Filtered before anything is chosen from it, so a line this turn may not read neither shows nor counts.
        let stays = store.room_stays(&room.id);
        let readable = crate::chat::room_input::readable_for(&self.hub, basis, &stays, &self.cfg.id, all);
        let lines = entries(&readable);
        // Files named as the room's prompt names them: one the person was not given a path to stays without it.
        let too_old: std::collections::HashSet<std::path::PathBuf> =
            crate::agent::hq::split_room_files(&self.hub.store, Some(basis), &self.cfg.id)
                .too_old
                .into_iter()
                .collect();
        let labels = crate::chat::room_labels::Labels::of(&self.hub, basis, &stays);
        Some(self.quote(&lines, |e| {
            let line = crate::chat::group::line(&self.hub, &room, e, &self.cfg, &too_old, labels.as_ref());
            acp::truncate(&line, PREFACE_QUOTE)
        }))
    }

    /// `lines` as quoted lines, without the ones this turn is answering.
    fn quote(&self, lines: &[Entry], quoted: impl Fn(&Entry) -> String) -> Vec<String> {
        lines.iter().filter(|e| !self.turn_entries.contains(&e.id)).map(quoted).collect()
    }

    /// Whether the preface speaks of a room: what comes after its messages names the prompt, not "the user's message".
    fn in_room(&self) -> bool {
        self.active_group.is_some()
            || self.hub.store.bot(&self.lane.chat).ok().flatten().is_some_and(|r| r.config.is_group())
    }

    /// The latest messages of the lane, for a new session that knows nothing of them, after `why`.
    fn latest_preface(&self, why: &str) -> Option<String> {
        let mut lines = self.lane_lines(<[Entry]>::to_vec)?;
        let skip = lines.len().saturating_sub(PREFACE_MESSAGES);
        let lines = lines.split_off(skip);
        (!lines.is_empty()).then(|| {
            format!("[Kith] {why} The latest messages, oldest first:\n{}\n{}", lines.join("\n"), self.continue_from())
        })
    }

    fn continue_from(&self) -> &'static str {
        if self.in_room() { "Continue from the prompt below." } else { "Continue from the user's message below." }
    }

    /// A backup's new session knows nothing of the conversation: the latest messages go ahead of the user's.
    pub(super) fn backup_preface(&self) -> Option<String> {
        self.latest_preface("You are picking this conversation up on a backup account: the usual one is out of usage.")
    }

    /// The agent's main account changed, and a session is only loaded under the account that made it: the new one is
    /// told the latest messages, as a backup's is.
    pub(super) fn account_preface(&self) -> Option<String> {
        self.latest_preface(
            "You are picking this conversation up on another account: the agent's main account changed, and its \
             earlier session belongs to the old one.",
        )
    }

    /// A session dropped for being wider than the agent's mode (`session_mode`): its successor is told the latest
    /// messages.
    pub(super) fn narrowed_preface(&self) -> Option<String> {
        self.latest_preface(
            "You are picking this conversation up in a new session: the earlier one had more access than the agent has \
             now.",
        )
    }

    /// The chat's earlier session is not one this run continues (`kith_kernel::launch::isolated`): the new one is told the
    /// latest messages.
    pub(super) fn restart_preface(&self) -> Option<String> {
        self.latest_preface("This is a new session of this chat.")
    }

    /// The agent's own account, back after its limit, loads its old session, which missed what the backup answered:
    /// those messages, if there are any.
    pub(super) fn recovery_preface(&self) -> Option<String> {
        // In a room the lane holds every agent's replies: only this agent's own count as its last reply or as a backup's
        // answer for it. A 1:1 lane holds nobody else's, and its entries may carry no author.
        let in_room = self.in_room();
        let mine = |e: &Entry| e.kind == EntryKind::Agent.as_str() && (!in_room || e.data["author"] == self.cfg.id);
        let answered_by_backup = |e: &Entry| mine(e) && !e.data["answeredBy"].is_null();
        let lines = self.lane_lines(|all| {
            // Everything after the agent's own last reply.
            let own_last =
                all.iter().rposition(|e| mine(e) && e.data["answeredBy"].is_null() && e.data["final"] == true);
            let after = own_last.map_or(all, |i| &all[i + 1..]);
            if after.iter().any(answered_by_backup) { after.to_vec() } else { Vec::new() }
        })?;
        (!lines.is_empty()).then(|| {
            format!(
                "[Kith] While your account was out of usage, a backup account answered here. The messages since your last \
                 reply, oldest first:\n{}\n{}",
                lines.join("\n"),
                self.continue_from()
            )
        })
    }
}

/// A 1:1 line: every person is "the user", the agent's own replies are "you".
fn plain_line(e: &Entry) -> String {
    let who = if e.kind == EntryKind::User.as_str() { "the user" } else { "you" };
    format!("{who}: \"{}\"", acp::truncate(e.data["text"].as_str().unwrap_or_default(), PREFACE_QUOTE))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the guest, the room or the group chat reads when the turn stopped part-way: true for them, no account named.
    #[test]
    fn the_part_way_text_for_a_person_names_no_account_and_does_not_claim_none_is_left() {
        let text = OutText::with_person(PART_WAY, PART_WAY_PERSON);
        assert_eq!(text.for_person(), PART_WAY_PERSON);
        assert_eq!(text.to_string(), PART_WAY, "the owner reads the account sentence");
        assert!(!PART_WAY_PERSON.contains("account") && !PART_WAY_PERSON.contains("Try again later"));
        assert!(PART_WAY_PERSON.contains("half done") && PART_WAY_PERSON.contains("Send a message"));
    }
}
