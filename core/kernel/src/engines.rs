//! The coding engines Kith can run an agent on, as one table (docs/plans/core-design.md section 7). The host's 27
//! harnesses are the base; hermes, which the host did not know, is a row too. Data plus pure functions: detection
//! takes the lookup of a program on PATH as an argument, so the host (with its hydrated PATH) and the CLI (with the
//! plain one) share the rows and keep their own search.
//!
//! Nothing here starts a process. The host runs the sign-in probes and the install and login commands in its own
//! terminal; `kith engines install|login <id>` prints them.

mod boxed;
mod caps;
mod effort;
mod table;
mod tui;
pub use boxed::CodexBox;
pub use caps::{
    DEFAULT, HERMES_REFUSES_WITHOUT_BYPASS, RunKind, allows_granted_mcp_asks, canonical, refusal,
    refuses_unbypassed, session_modes, takes_feed_entry,
};
pub use effort::{EFFORT_LEVELS, effort_for};
pub use table::ENGINES;
pub use tui::{RunInputs, Tui, toml as toml_value, tui_argv};
// On a line of its own, away from the list above: another change edits that list.
pub use caps::mode_no_wider;

use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// One engine.
pub struct Engine {
    /// Stable: stored bots and agents name an engine by it.
    pub id: &'static str,
    /// Other names that mean this engine (the kernel's `agy` is the host's `antigravity`).
    pub aliases: &'static [&'static str],
    pub name: &'static str,
    /// CLI names that mean "installed on this machine", best first.
    pub bins: &'static [&'static str],
    /// The installed CLI's native ACP mode (`{bin}` = resolved binary path).
    pub local: Option<&'static str>,
    /// Entry in the ACP registry (adapter or pinned build).
    pub registry: Option<&'static str>,
    /// What to tell someone setting it up by hand.
    pub setup: &'static str,
    /// How Kith installs the CLI for you.
    pub install: Option<Install>,
    /// Shell command that signs in (`{bin}` = the CLI); empty: not known.
    pub login: &'static str,
    /// How to tell whether it's signed in without starting it.
    pub signed_in: Option<SignInCheck>,
    /// Where the model list comes from.
    pub models: Models,
    /// How a one-shot run (`kith ask`) talks to it.
    pub oneshot: Oneshot,
    /// Environment variables the engine reads for its own key (feeds `secrets`).
    pub env: &'static [&'static str],
    /// What Kith can hold the engine to. Unknown is not enforced.
    pub enforces: Enforces,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// A vendor install script (`curl … | bash`), Unix only.
    Script(&'static str),
    /// Vendor install scripts for Unix and for Windows (PowerShell).
    Scripts {
        unix: &'static str,
        windows: &'static str,
    },
    /// A global npm package, installed on the computer's Node or else Kith's.
    Npm(&'static str),
}

impl Install {
    /// The command to run on this platform; `npm` turns a package into the install command (the host runs it on
    /// Kith's own Node when the computer has none). `None`: nothing Kith can run here.
    pub fn command(self, unix: bool, npm: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        match self {
            Self::Script(s) | Self::Scripts { unix: s, .. } if unix => Some(s.to_owned()),
            Self::Script(_) => None,
            Self::Scripts { windows, .. } => Some(windows.to_owned()),
            Self::Npm(pkg) => npm(pkg),
        }
    }
}

/// `<bin> <args>`, judged by exit code and stdout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignInCheck {
    pub args: &'static str,
    pub ok: Predicate,
}

/// What the probe's answer must be for "signed in".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Predicate {
    /// The command exits 0.
    ExitOk,
    /// Stdout is a JSON object whose top-level key is `true`.
    JsonTrue(&'static str),
    /// Stdout says "logged in" and not "not logged in".
    SaysLoggedIn,
}

impl Predicate {
    pub fn eval(self, success: bool, out: &str) -> bool {
        match self {
            Self::ExitOk => success,
            Self::JsonTrue(key) => serde_json::from_str::<Value>(out).is_ok_and(|v| v[key] == true),
            Self::SaysLoggedIn => {
                let out = out.to_lowercase();
                out.contains("logged in") && !out.contains("not logged in")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Models {
    /// The ACP session's config options.
    Acp,
    /// Not listed (the engine picks its own, or a flag names one).
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Oneshot {
    /// Over ACP: open a session, send the task, collect the answer (A2b).
    Acp,
    /// The engine's own one-shot command (`{bin}` = the CLI): claude until ACP is shown to report the same cost as
    /// `claude -p --output-format json`, and engines with no ACP mode.
    Native(&'static str),
}

/// How far a run may reach outside what it was asked to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    ReadOnly,
    /// Writes in its folders; anything more is asked of Kith.
    Workspace,
    /// No sandbox, no asking.
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RolePrompt {
    /// Not known to be deliverable.
    None,
    /// A flag or config option on the command line.
    Flag,
    /// An environment variable.
    Env,
    /// In front of the first message.
    FirstMessage,
}

impl RolePrompt {
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Flag => "flag",
            Self::Env => "env",
            Self::FirstMessage => "first-message",
        }
    }
}

/// What Kith can make an engine do for a run. A guest run needs the hooks; an engine without them is not offered to guests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enforces {
    /// Tool hooks (`PreToolUse` deny, `PermissionDenied`, the ledger) written into the engine's settings.
    pub tool_hooks: bool,
    /// The engine takes a permission mode (ask, auto-edit, bypass) from Kith.
    pub permission_modes: bool,
    /// Per-run MCP servers (the ones an agent is granted).
    pub per_run_mcp: bool,
    pub role_prompt: RolePrompt,
}

impl Enforces {
    pub const NONE: Self = Self {
        tool_hooks: false,
        permission_modes: false,
        per_run_mcp: false,
        role_prompt: RolePrompt::None,
    };
    pub const CLAUDE: Self = Self {
        tool_hooks: true,
        permission_modes: true,
        per_run_mcp: true,
        role_prompt: RolePrompt::Flag,
    };
}

impl Engine {
    /// Speaks ACP one way or the other.
    pub fn has_acp(&self) -> bool {
        self.local.is_some() || self.registry.is_some()
    }

    /// `local`, `registry`, both or neither, as the table lists it.
    pub fn acp_modes(&self) -> Vec<&'static str> {
        [
            self.local.map(|_| "local"),
            self.registry.map(|_| "registry"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Whether Kith can hold a guest run (an invited person's, a bot guest's) to its rules on this engine: the tool
    /// hooks (deny rules, the ledger), a permission mode to confine them to, and per-run MCP servers (only
    /// `kithpermit`). Only Claude Code has all three today; a guest run on any other engine is refused at launch and the
    /// app hides the engine from guest-facing choices. The owner may run any engine.
    pub const fn serves_guests(&self) -> bool {
        self.enforces.tool_hooks && self.enforces.permission_modes && self.enforces.per_run_mcp
    }

    /// The sign-in command with `{bin}` resolved. Empty when none is known.
    pub fn login_command(&self, bin: &str) -> String {
        self.login.replace("{bin}", bin)
    }
}

/// An engine by id or alias.
pub fn find(name: &str) -> Option<&'static Engine> {
    ENGINES
        .iter()
        .find(|e| e.id == name || e.aliases.contains(&name))
}

/// An engine by its id only: what a stored bot's backend names.
pub fn by_id(id: &str) -> Option<&'static Engine> {
    ENGINES.iter().find(|e| e.id == id)
}

/// The first of the engine's programs the lookup finds: the name it was found as, and where.
pub fn detect(
    e: &Engine,
    which: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<(&'static str, PathBuf)> {
    e.bins
        .iter()
        .find_map(|b| which(b).map(|p| (*b, p)))
        .or_else(|| native_claude(e))
}

/// Windows: the native installer puts `claude.exe` in `%USERPROFILE%\.local\bin` and leaves that folder off PATH.
fn native_claude(e: &Engine) -> Option<(&'static str, PathBuf)> {
    if !cfg!(windows) || e.id != "claude" {
        return None;
    }
    let home = std::env::var_os("USERPROFILE")?;
    native_claude_in(Path::new(&home))
}

fn native_claude_in(home: &Path) -> Option<(&'static str, PathBuf)> {
    let exe = home.join(".local").join("bin").join("claude.exe");
    exe.is_file().then_some(("claude", exe))
}

/// One engine as `kith engines --json` lists it. `signed_in` is `null`: the probes run programs, which the host does
/// on its own schedule and this crate never.
pub fn describe(e: &Engine, which: &dyn Fn(&str) -> Option<PathBuf>) -> Value {
    let found = detect(e, which);
    json!({
        "id": e.id,
        "name": e.name,
        "aliases": e.aliases,
        "installed": found.is_some(),
        "path": found.map(|(_, p)| p.to_string_lossy().into_owned()),
        "signed_in": null,
        "acp": e.acp_modes(),
        "oneshot": match e.oneshot {
            Oneshot::Acp => json!("acp"),
            Oneshot::Native(_) => json!("native"),
        },
        "enforces": {
            "tool_hooks": e.enforces.tool_hooks,
            "permission_modes": e.enforces.permission_modes,
            "per_run_mcp": e.enforces.per_run_mcp,
            "role_prompt": e.enforces.role_prompt.name(),
            "interactive": e.can(RunKind::Terminal),
        },
        "kinds": {
            "terminal": e.can(RunKind::Terminal),
            "oneshot": e.can(RunKind::OneShot),
            "chat": e.can(RunKind::Chat),
        },
    })
}

/// How to start `e` for a run, as `kith kernel engines launch <id> --json` prints it and `kith <agent> --launch-json`
/// copies into the launch object: the engine's id, its own ACP mode as a program (`acp`, null when the CLI is not
/// installed or has no ACP mode of its own: the host then starts the registry build named in `registry`), how the
/// role prompt reaches it, and whether it can serve guests. Nothing here starts a process.
pub fn launch_spec(e: &Engine, which: &dyn Fn(&str) -> Option<PathBuf>) -> Value {
    let found = detect(e, which);
    let acp = match (e.local, &found) {
        (Some(template), Some((_, path))) => {
            let args: Vec<&str> = template
                .strip_prefix("{bin}")
                .unwrap_or(template)
                .split_whitespace()
                .collect();
            json!({ "command": path.to_string_lossy(), "args": args, "env": {} })
        }
        _ => Value::Null,
    };
    json!({
        "engine": e.id,
        "installed": found.is_some(),
        "acp": acp,
        "registry": e.registry,
        "role_prompt": e.enforces.role_prompt.name(),
        "serves_guests": e.serves_guests(),
        "interactive": e.can(RunKind::Terminal),
    })
}

/// `kith engines --json`.
pub fn list_json(which: &dyn Fn(&str) -> Option<PathBuf>) -> String {
    let engines: Vec<Value> = ENGINES.iter().map(|e| describe(e, which)).collect();
    json!({ "engines": engines }).to_string()
}

/// `kith engines`: one line per engine.
pub fn list_text(which: &dyn Fn(&str) -> Option<PathBuf>) -> String {
    let mut out = String::new();
    for e in ENGINES {
        let state = if detect(e, which).is_some() {
            "installed"
        } else {
            "not installed"
        };
        let _ = writeln!(out, "{:<12} {:<22} {state}", e.id, e.name);
    }
    out
}

/// The command `kith engines install <id>` prints, for this platform.
pub fn install_text(e: &Engine, unix: bool) -> Result<String, String> {
    let npm = |pkg: &str| Some(format!("npm install -g {pkg}"));
    e.install
        .and_then(|i| i.command(unix, &npm))
        .ok_or_else(|| {
            format!(
                "No install command for {} on this platform. {}",
                e.name, e.setup
            )
        })
}

/// The command `kith engines login <id>` prints; `{bin}` is the program found, else the engine's first name.
pub fn login_text(e: &Engine, which: &dyn Fn(&str) -> Option<PathBuf>) -> Result<String, String> {
    if e.login.is_empty() {
        return Err(format!(
            "No sign-in command known for {}. {}",
            e.name, e.setup
        ));
    }
    let bin = detect(e, which).map_or_else(|| e.bins[0].to_owned(), |(b, _)| b.to_owned());
    Ok(e.login_command(&bin))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_native_claude_install_is_found_off_path() {
        let home = std::env::temp_dir().join(format!("kith-eng-{}", std::process::id()));
        let bin = home.join(".local").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert!(native_claude_in(&home).is_none());
        std::fs::write(bin.join("claude.exe"), b"").unwrap();
        assert_eq!(native_claude_in(&home).unwrap().1, bin.join("claude.exe"));
        std::fs::remove_dir_all(&home).unwrap();
    }

    fn nothing(_: &str) -> Option<PathBuf> {
        None
    }

    #[test]
    fn ids_and_aliases_are_unique() {
        let mut seen = HashSet::new();
        for e in ENGINES {
            assert!(seen.insert(e.id), "{} twice", e.id);
            for a in e.aliases {
                assert!(seen.insert(a), "alias {a} twice");
            }
        }
    }

    #[test]
    fn alias_finds_the_row() {
        assert_eq!(find("agy").map(|e| e.id), Some("antigravity"));
        assert_eq!(find("claude-code").map(|e| e.id), Some("claude"));
        assert_eq!(find("codex").map(|e| e.id), Some("codex"));
        assert!(find("nope").is_none());
        // A stored backend id is matched by id only, as the host always did.
        assert!(by_id("agy").is_none());
        assert!(by_id("antigravity").is_some());
    }

    #[test]
    fn every_kernel_harness_has_a_row() {
        for id in ["claude", "codex", "pi", "agy", "hermes", "qwen", "opencode"] {
            assert!(find(id).is_some(), "{id} has no row");
        }
        // Dropped with harness.py: nothing in Kith can run it.
        assert!(find("dsh").is_none());
    }

    #[test]
    fn host_rows_are_the_acp_ones() {
        assert_eq!(ENGINES.iter().filter(|e| e.has_acp()).count(), 28);
        assert!(find("hermes").unwrap().has_acp());
    }

    #[test]
    fn only_claude_enforces_hooks() {
        let hooked: Vec<_> = ENGINES
            .iter()
            .filter(|e| e.enforces.tool_hooks)
            .map(|e| e.id)
            .collect();
        assert_eq!(hooked, ["claude"]);
    }

    #[test]
    fn detection_uses_the_injected_lookup_and_alias_binaries() {
        let cursor = find("cursor").unwrap();
        assert!(detect(cursor, &nothing).is_none());
        // Installed under its second program name.
        let which = |b: &str| (b == "agent").then(|| PathBuf::from("/x/agent"));
        assert_eq!(
            detect(cursor, &which),
            Some(("agent", PathBuf::from("/x/agent")))
        );
        // The first name wins when both exist.
        let both = |b: &str| Some(PathBuf::from(format!("/x/{b}")));
        assert_eq!(detect(cursor, &both).map(|(b, _)| b), Some("cursor-agent"));
    }

    #[test]
    fn describe_lists_state_without_running_anything() {
        let which = |b: &str| (b == "claude").then(|| PathBuf::from("/x/claude"));
        let v: Value = serde_json::from_str(&list_json(&which)).unwrap();
        let rows = v["engines"].as_array().unwrap();
        assert_eq!(rows.len(), ENGINES.len());
        let claude = rows.iter().find(|r| r["id"] == "claude").unwrap();
        assert_eq!(claude["installed"], true);
        assert_eq!(claude["oneshot"], "native");
        assert_eq!(claude["enforces"]["tool_hooks"], true);
        assert!(claude["signed_in"].is_null());
        let pi = rows.iter().find(|r| r["id"] == "pi").unwrap();
        assert_eq!(pi["enforces"]["interactive"], false);
        assert_eq!(
            pi["kinds"],
            json!({"terminal": false, "oneshot": false, "chat": true})
        );
        assert_eq!(
            launch_spec(find("pi").unwrap(), &which)["interactive"],
            false
        );
        assert_eq!(
            launch_spec(find("codex").unwrap(), &which)["interactive"],
            true
        );
        let agy = rows.iter().find(|r| r["id"] == "antigravity").unwrap();
        assert_eq!(agy["installed"], false);
        assert_eq!(agy["aliases"], json!(["agy"]));
    }

    #[test]
    fn sign_in_predicates() {
        assert!(Predicate::JsonTrue("loggedIn").eval(true, r#"{"loggedIn":true}"#));
        assert!(!Predicate::JsonTrue("loggedIn").eval(true, r#"{"loggedIn":false}"#));
        assert!(!Predicate::JsonTrue("loggedIn").eval(true, "not json"));
        assert!(Predicate::SaysLoggedIn.eval(false, "Logged in as x"));
        assert!(!Predicate::SaysLoggedIn.eval(true, "Not logged in"));
        assert!(Predicate::ExitOk.eval(true, ""));
        assert!(!Predicate::ExitOk.eval(false, "ok"));
    }

    #[test]
    fn install_and_login_commands() {
        let claude = find("claude").unwrap();
        assert!(install_text(claude, true).unwrap().starts_with("curl"));
        assert!(
            install_text(claude, false)
                .unwrap()
                .starts_with("powershell")
        );
        // A Unix-only script has nothing on Windows.
        assert!(install_text(find("opencode").unwrap(), false).is_err());
        assert_eq!(
            install_text(find("gemini").unwrap(), true).unwrap(),
            "npm install -g @google/gemini-cli"
        );
        assert_eq!(login_text(claude, &nothing).unwrap(), "claude auth login");
        let which = |b: &str| (b == "agent").then(|| PathBuf::from("/x/agent"));
        assert_eq!(
            login_text(find("cursor").unwrap(), &which).unwrap(),
            "NO_OPEN_BROWSER=1 agent login"
        );
        assert!(login_text(find("hermes").unwrap(), &nothing).is_err());
    }

    #[test]
    fn only_an_engine_with_every_hook_serves_guests() {
        let guests: Vec<&str> = ENGINES
            .iter()
            .filter(|e| e.serves_guests())
            .map(|e| e.id)
            .collect();
        assert_eq!(
            guests,
            ["claude"],
            "a guest run's rules are enforced by Claude Code alone"
        );
    }

    #[test]
    fn launch_spec_starts_the_installed_cli_in_its_acp_mode() {
        let which = |b: &str| (b == "gemini").then(|| PathBuf::from("/x/gemini"));
        let spec = launch_spec(find("gemini").unwrap(), &which);
        assert_eq!(spec["engine"], "gemini");
        assert_eq!(
            spec["acp"],
            json!({"command": "/x/gemini", "args": ["--acp"], "env": {}})
        );
        assert_eq!(spec["registry"], "gemini");
        assert_eq!(spec["serves_guests"], false);
        // Not installed: the host starts the registry build.
        let spec = launch_spec(find("gemini").unwrap(), &nothing);
        assert!(spec["acp"].is_null() && spec["installed"] == false);
        // An alias names the same row.
        assert_eq!(
            launch_spec(find("agy").unwrap(), &nothing)["engine"],
            find("agy").unwrap().id
        );
    }
}
