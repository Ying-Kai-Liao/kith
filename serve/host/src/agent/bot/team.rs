//! A lead's turn in a team room (designs/2026-12-08-team-agents T8): its run token's team scope, set from the host's own rows at
//! the start of each turn, and the one line that tells the lead it leads.

use super::Actor;
use crate::store::Lane;

impl Actor {
    /// Sets the scope of this turn on the process's token and answers the line the prompt carries: only a turn that gets a team
    /// scope has one. The process lives across turns and lanes, so the scope is the turn's: cleared when the lane is no goal's.
    pub(super) fn team_turn(&self, lane: &Lane) -> Option<String> {
        let agent = self.cfg.hq_agent.as_deref()?;
        let grant = self.conn.as_ref()?.run_grant.as_ref()?;
        if self.cfg.person.is_some() || self.is_room_actor() {
            return None;
        }
        let scope = crate::team::scope::scope_for(&self.hub.store, agent, lane);
        let said = scope.as_ref().map(|s| crate::team::scope::prompt_line(&self.hub.store, s));
        grant.set_team(scope);
        said
    }
}
