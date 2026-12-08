//! A lead's turn in a team room (designs/2026-12-08-team-agents T8): its run token's team scope, set from the host's own rows at
//! the start of each turn, and the one line that tells the lead it leads.

use super::Actor;
use crate::store::Lane;

impl Actor {
    /// The message of the owner's this turn answers, for a goal to open on: its conversation's opening line (fixed once, when
    /// the conversation opened). A kicked turn answers no message of Kai's.
    pub(super) fn team_trigger(&self) -> Option<String> {
        let conversation = self.active_group.as_ref()?.conversation.as_deref();
        crate::team::scope::owner_trigger(&self.hub.store, conversation)
    }

    /// The turn is over: its scope goes with it, so a process idling between turns holds none.
    pub(super) fn end_team_turn(&self) {
        if let Some(grant) = self.conn.as_ref().and_then(|c| c.run_grant.as_ref()) {
            grant.set_team(None);
        }
    }

    /// Sets the scope of this turn on the process's token and answers the line the prompt carries: only a turn that gets a team
    /// scope has one. The process lives across turns and lanes, so the scope is the turn's: cleared when the lane is no goal's.
    pub(super) fn team_turn(&self, lane: &Lane) -> Option<String> {
        let agent = self.cfg.hq_agent.as_deref()?;
        let grant = self.conn.as_ref()?.run_grant.as_ref()?;
        if self.cfg.person.is_some() || self.is_room_actor() {
            return None;
        }
        let scope = crate::team::scope::scope_for(&self.hub.store, agent, lane, self.team_trigger());
        let said = scope.as_ref().map(|s| crate::team::scope::prompt_line(&self.hub.store, s));
        // The lead's turn starts: what the goal thread holds so far is seen (T5). The sweep kicks again for anything above it.
        if let Some(goal) = scope.as_ref().and_then(|s| s.goal.as_deref()) {
            let _ = self.hub.store.team_lead_seen(goal);
        }
        grant.set_team(scope);
        said
    }
}
