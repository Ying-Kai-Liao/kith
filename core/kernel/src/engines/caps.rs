//! What an engine can do and be held to: the kinds of run it takes, its session modes, and which runs Kith refuses
//! or lets through.

use super::{Engine, Oneshot, Reach};

/// The engine an agent runs on when nothing names one.
pub const DEFAULT: &str = "claude";

/// The one word for an engine that has two: nothing and `claude-code` are [`DEFAULT`], anything else stays as given.
/// Case-sensitive, as the launch is; a caller that takes any case lower-cases first. `agy` is not rewritten to its table
/// id: stored session ids are `agy:<id>`.
pub fn canonical(name: &str) -> &str {
    match name {
        "" | "claude-code" => DEFAULT,
        other => other,
    }
}

/// Whether an owner's task gets the Feed token in an MCP entry of its own. Codex only; not the same question as
/// `per_run_mcp`, which would add hermes and pi.
pub fn takes_feed_entry(id: &str) -> bool {
    id == "codex"
}

/// A way to run an engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunKind {
    /// `kith <agent>` in a terminal: the engine's own TUI.
    Terminal,
    /// One task, one answer (`kith ask`, a routine, a helper).
    OneShot,
    /// A conversation over ACP.
    Chat,
}

impl Engine {
    /// Whether Kith has a way to start this kind of run on the engine. The table only: not whether it is installed or
    /// signed in here, and not whether a particular run is allowed (see [`refuses_unbypassed`]).
    pub fn can(&self, kind: RunKind) -> bool {
        match kind {
            // Claude by its own launch; the rest are those `tui_argv` builds a command for.
            RunKind::Terminal => matches!(self.id, "claude" | "codex" | "hermes"),
            // Claude by its own command. Another engine over ACP, through its CLI's own mode, or else through a
            // registry adapter only when Kith sets its session modes: any other would run in the adapter's default.
            RunKind::OneShot => {
                self.id == "claude"
                    || (self.oneshot == Oneshot::Acp
                        && (self.local.is_some()
                            || !session_modes(self.id, Reach::Workspace).is_empty()))
            }
            RunKind::Chat => self.has_acp(),
        }
    }
}

/// The ACP session modes that hold `engine` to `reach`, the current adapter's id first. Empty: Kith doesn't know this
/// engine's modes and leaves its session in the mode it starts in.
pub fn session_modes(engine: &str, reach: Reach) -> &'static [&'static str] {
    match (engine, reach) {
        // codex-acp 2.x, then the Zed adapter's ids. Not 2.x's default "agent": codex's own reviewer answers its asks.
        ("codex", Reach::ReadOnly) => &["read-only"],
        ("codex", Reach::Workspace) => &["workspace-write", "auto"],
        ("codex", Reach::Full) => &["agent-full-access", "full-access"],
        // `hermes acp`: its modes (default, accept_edits, dont_ask) are edit-approval policies only, not a fence for shell
        // commands (see [`refuses_unbypassed`]). So while that refuses, only dont_ask is used.
        ("hermes", Reach::ReadOnly) if !HERMES_REFUSES_WITHOUT_BYPASS => &["default"],
        ("hermes", Reach::Workspace) if !HERMES_REFUSES_WITHOUT_BYPASS => &["accept_edits"],
        ("hermes", Reach::Full) => &["dont_ask"],
        _ => &[],
    }
}

/// Each engine's permission modes, narrow to wide, by its own ids; ids on one step allow the same. Codex has a list per
/// adapter (2.x, then Zed's). `agent` is wider than `workspace-write`: codex's own reviewer answers its asks. Finer than
/// [`Reach`], which puts Claude's `acceptEdits` and `auto` together.
const MODE_LADDERS: &[(&str, &[&[&str]])] = &[
    (
        "codex",
        &[
            &["read-only"],
            &["workspace-write"],
            &["agent"],
            &["agent-full-access"],
        ],
    ),
    ("codex", &[&["read-only"], &["auto"], &["full-access"]]),
    (
        "claude",
        &[
            &["plan"],
            &["default", "dontAsk"],
            &["acceptEdits"],
            &["auto"],
            &["bypassPermissions"],
        ],
    ),
];

/// Whether a session that reports mode `reported` lets the agent do no more than mode `asked` does. No report, or an id
/// no list has (a `permission-profile:*`, a new one), counts as more, unless `asked` is the widest there is.
pub fn mode_no_wider(engine: &str, reported: Option<&str>, asked: &str) -> bool {
    reported == Some(asked)
        || MODE_LADDERS
            .iter()
            .filter(|(id, _)| *id == engine)
            .any(|(_, ladder)| {
                let rank = |mode: &str| ladder.iter().position(|step| step.contains(&mode));
                rank(asked).is_some_and(|asked| {
                    asked + 1 == ladder.len()
                        || reported.and_then(rank).is_some_and(|now| now <= asked)
                })
            })
}

/// THE switch for refusing Hermes runs that are not in bypass mode. Kai's decision (2026-11-27: "Refuse"), not a default. Flip it to `false` to get Hermes as it was before
/// (such runs start in `accept_edits` / `default`); nothing else needs to change but the Hermes tests that pin the refusal
/// (here and in serve/host/src/runonce.rs).
///
/// Why true: Hermes's ACP modes only gate file edits. Shell approval follows `approvals.mode` in `~/.hermes/config.yaml`
/// (default "smart": a guardian model approves flagged commands before any ACP ask), which Kith leaves alone and no
/// env or ACP call overrides. A non-bypass run once ran `rm -rf` unasked.
pub const HERMES_REFUSES_WITHOUT_BYPASS: bool = true;

/// Whether a run without bypass must be refused on `engine` before it is spawned, because no mode or sandbox Kith can
/// set holds it to its folders. Every caller (run-once, engine-run) asks here; an empty [`session_modes`] alone would
/// not do, since an empty list means "leave the engine's own mode". Interactive terminal sessions never ask.
pub fn refuses_unbypassed(engine: &str) -> bool {
    HERMES_REFUSES_WITHOUT_BYPASS && engine == "hermes"
}

/// What to tell the person when [`refuses_unbypassed`] stops a run.
pub fn refusal(engine: &str) -> String {
    format!(
        "{engine} can't be held to its folders unless the agent is in bypass mode: its permission modes cover file edits, \
         not shell commands, so this run was not started. Run the agent in bypass mode, or use another engine."
    )
}

/// Whether a run without approval may still allow (once) the agent's ask to run a tool of an MCP server the owner granted
/// it. Only codex-acp: its own per-tool approval refuses every tool of any server, and it names the server in the ask's
/// structured fields. A run-once ask on any other engine stays refused (design 2026-11-21-harness-oneshots, H3).
pub fn allows_granted_mcp_asks(engine: &str) -> bool {
    engine == "codex"
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::engines::{ENGINES, RolePrompt, RunInputs, find, tui_argv};

    fn ids(kind: RunKind) -> Vec<&'static str> {
        ENGINES
            .iter()
            .filter(|e| e.can(kind))
            .map(|e| e.id)
            .collect()
    }

    #[test]
    fn each_kind_of_run_has_its_engines() {
        assert_eq!(ids(RunKind::Terminal), ["claude", "codex", "hermes"]);
        let every: Vec<&str> = ENGINES.iter().map(|e| e.id).collect();
        assert_eq!(every.len(), 28);
        assert_eq!(ids(RunKind::Chat), every);
        let oneshot: Vec<&str> = every
            .into_iter()
            .filter(|id| !["pi", "amp", "vibe", "antigravity"].contains(id))
            .collect();
        assert_eq!(oneshot.len(), 24);
        assert_eq!(ids(RunKind::OneShot), oneshot);
    }

    #[test]
    fn claude_has_two_other_spellings_and_case_counts() {
        for name in ["", "claude-code", "claude"] {
            assert_eq!(canonical(name), DEFAULT, "{name}");
        }
        for name in ["Claude", "codex", "agy", "antigravity", "nope"] {
            assert_eq!(canonical(name), name);
        }
    }

    #[test]
    fn only_codex_takes_a_feed_entry() {
        let takes: Vec<&str> = ENGINES
            .iter()
            .map(|e| e.id)
            .filter(|id| takes_feed_entry(id))
            .collect();
        assert_eq!(takes, ["codex"]);
    }

    #[test]
    fn a_terminal_run_is_what_tui_argv_builds() {
        for e in ENGINES.iter().filter(|e| e.id != "claude") {
            assert_eq!(
                e.can(RunKind::Terminal),
                tui_argv(e.id, &RunInputs::default()).is_some(),
                "{}",
                e.id
            );
        }
    }

    #[test]
    fn a_mode_is_no_wider_only_when_it_is_known_to_allow_no_more() {
        let ladders: [(&str, &[&str]); 3] = [
            (
                "codex",
                &["read-only", "workspace-write", "agent", "agent-full-access"],
            ),
            ("codex", &["read-only", "auto", "full-access"]),
            (
                "claude",
                &[
                    "plan",
                    "default",
                    "acceptEdits",
                    "auto",
                    "bypassPermissions",
                ],
            ),
        ];
        for (engine, ladder) in ladders {
            for (a, asked) in ladder.iter().enumerate() {
                for (r, reported) in ladder.iter().enumerate() {
                    let no_wider = r <= a || a + 1 == ladder.len();
                    assert_eq!(
                        mode_no_wider(engine, Some(reported), asked),
                        no_wider,
                        "{engine}: {reported} for {asked}"
                    );
                }
                let top = a + 1 == ladder.len();
                for unknown in [None, Some("surprise"), Some("permission-profile:x")] {
                    assert_eq!(
                        mode_no_wider(engine, unknown, asked),
                        top,
                        "{engine}: {unknown:?} for {asked}"
                    );
                }
            }
        }
        assert!(mode_no_wider("claude", Some("dontAsk"), "default"));
        assert!(mode_no_wider("claude", Some("default"), "dontAsk"));
        assert!(!mode_no_wider("hermes", None, "dont_ask"));
    }

    #[test]
    fn hermes_is_an_owner_only_acp_row_with_its_three_session_modes() {
        let h = find("hermes").unwrap();
        assert_eq!(h.local, Some("{bin} acp"));
        assert!(matches!(h.oneshot, Oneshot::Acp));
        assert!(h.enforces.per_run_mcp && !h.enforces.tool_hooks && !h.serves_guests());
        assert_eq!(h.enforces.role_prompt, RolePrompt::FirstMessage);
        assert_eq!(session_modes("hermes", Reach::Full), ["dont_ask"]);
        // Its modes gate edits, not shell commands: only the run that asks for nothing is held to anything.
        assert_eq!(
            session_modes("hermes", Reach::Workspace).is_empty(),
            HERMES_REFUSES_WITHOUT_BYPASS
        );
        assert_eq!(
            session_modes("hermes", Reach::ReadOnly).is_empty(),
            HERMES_REFUSES_WITHOUT_BYPASS
        );
        assert_eq!(refuses_unbypassed("hermes"), HERMES_REFUSES_WITHOUT_BYPASS);
        assert!(
            !refuses_unbypassed("codex")
                && !refuses_unbypassed("claude")
                && !refuses_unbypassed("pi")
        );
    }
}
