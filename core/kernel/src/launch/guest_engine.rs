//! Which engine a non-owner's run takes. Guests only run on an engine that can hold them to Kith's rules
//! (`Engine::serves_guests`: today Claude Code). An agent whose own engine can't (agent.md `harness: codex`) is not refused to
//! its guests: their run is switched to the agent's guest engine (`agents.<agent>.guest_harness` of this Mac's settings,
//! Claude when unset) with the guest model (`guest_model`, else the engine's default). The owner's run is never switched.
//!
//! The switch is a pure function of who runs, the requested engine and two settings, decided at launch before the account
//! pick: everything after it (accounts, resumed sessions, the guest's own connectors) sees an ordinary Claude guest run. A
//! hand-edited setting naming an engine that can't serve guests is a refusal, never a fall-through to the other engine.

use crate::{accounts, engines};

/// Whether `harness` can hold a guest run to Kith's rules.
pub(super) fn serves(harness: &str) -> bool {
    engines::find(harness).is_some_and(engines::Engine::serves_guests)
}

/// The engine a run for `owner` on `harness` switches to, `None` when it keeps `harness`. `setting` is the agent's
/// `guest_harness` (empty: Claude). `Err` is the refusal when that setting names an engine that can't serve guests.
pub(super) fn switch(owner: bool, harness: &str, setting: &str) -> Result<Option<String>, String> {
    if owner || serves(harness) {
        return Ok(None);
    }
    let to = if setting.is_empty() {
        "claude"
    } else {
        setting
    };
    if !serves(to) {
        return Err(format!(
            "its guest engine is set to {to}, which can't serve guests (kith AGENT set guest-harness claude)"
        ));
    }
    Ok(Some(engines::find(to).map_or(to, |e| e.id).to_owned()))
}

/// [`switch`] with the agent's `guest_harness` setting read from this Mac's settings (`machine`): for a launch that is not
/// the plan (`kith kernel launch settings`).
pub fn switch_for(
    machine: &std::path::Path,
    agent: &str,
    owner: bool,
    harness: &str,
) -> Result<Option<String>, String> {
    switch(
        owner,
        harness,
        &super::assemble::guest_setting(machine, agent, "guest_harness"),
    )
}

/// The line a switched run says.
pub fn notice(agent: &str, person: &str, own: &str, to: &str) -> String {
    let name = engines::find(to).map_or(to, |e| e.name);
    format!("kith: {agent} for {person} runs on {name} (its own engine, {own}, can't serve guests)")
}

/// The engine an account entry (`codex:x`, `claude-api:main@opus`) runs on.
fn account_engine(entry: &str) -> &str {
    let id = accounts::split(entry)
        .0
        .split(':')
        .next()
        .unwrap_or_default();
    if id == "claude-api" { "claude" } else { id }
}

/// Whether a non-owner's `--account` names an engine that can't serve guests: refused before the account is used.
pub(super) fn account_refused(owner: bool, entry: &str) -> bool {
    !owner && !serves(account_engine(entry))
}

/// Whether a membership model stays on a switched run: the agent's own engine's model means nothing to the guest engine.
pub(super) fn keeps_member_model(switched: bool, model: &str) -> bool {
    !switched || model.is_empty() || accounts::is_claude_model(model)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_never_switches() {
        for h in ["codex", "claude", "gemini"] {
            assert_eq!(switch(true, h, ""), Ok(None), "{h}");
            assert_eq!(switch(true, h, "codex"), Ok(None), "{h}");
        }
    }

    #[test]
    fn a_guest_of_an_engine_that_cannot_serve_guests_runs_on_claude() {
        assert_eq!(switch(false, "codex", ""), Ok(Some("claude".to_owned())));
        assert_eq!(
            switch(false, "codex", "claude"),
            Ok(Some("claude".to_owned()))
        );
        // the alias is the engine
        assert_eq!(
            switch(false, "codex", "claude-code"),
            Ok(Some("claude".to_owned()))
        );
    }

    #[test]
    fn a_guest_of_a_claude_agent_is_not_switched() {
        assert_eq!(switch(false, "claude", ""), Ok(None));
        // even when the setting is nonsense: it is for agents that need it
        assert_eq!(switch(false, "claude", "codex"), Ok(None));
    }

    #[test]
    fn a_hand_edited_guest_engine_that_cannot_serve_guests_is_refused() {
        for bad in ["codex", "nope", "gemini"] {
            let why = switch(false, "codex", bad).unwrap_err();
            assert!(
                why.contains(bad) && why.contains("can't serve guests"),
                "{why}"
            );
        }
    }

    #[test]
    fn the_line_names_both_engines() {
        let l = notice("personal", "sam", "codex", "claude");
        assert_eq!(
            l,
            "kith: personal for sam runs on Claude Code (its own engine, codex, can't serve guests)"
        );
    }

    #[test]
    fn a_guest_account_of_an_engine_that_cannot_serve_guests_is_refused() {
        assert!(account_refused(false, "codex"));
        assert!(account_refused(false, "codex:x@gpt-5"));
        assert!(!account_refused(false, "claude"));
        assert!(!account_refused(false, "claude:work@opus"));
        assert!(!account_refused(false, "claude-api:main"));
        assert!(!account_refused(true, "codex"));
    }

    #[test]
    fn a_gpt_membership_model_is_dropped_on_a_switched_run_only() {
        assert!(!keeps_member_model(true, "gpt-6.1-terra"));
        assert!(keeps_member_model(true, "sonnet"));
        assert!(keeps_member_model(true, "claude-opus-4-5"));
        assert!(keeps_member_model(true, ""));
        assert!(keeps_member_model(false, "gpt-6.1-terra"));
    }
}
