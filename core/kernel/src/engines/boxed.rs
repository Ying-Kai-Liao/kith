//! The box of an owner's codex run that reads other people's text or declares service steps: what its sandbox may
//! not write (`read`: the agent's role, `~/.kith`, the kernel, the store, other agents) and not read (`deny`: files that
//! hold secrets). The launch computes it (`launch::codex_box`); each of the three codex paths builds its permission
//! profile from the same JSON, handed over as `KITH_RUN_BOX`, so none of them can drift from the others. The commands the
//! box runs also get uv folders of the agent's own (`uv_env`): uv runs code from them, so the owner's stay read-only.
//! Design 2026-12-07-sandboxed-service-steps, packages A and A2.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::tui::toml;
use crate::launch::codex_box::cache_dirs;

/// The paths a run's sandbox sees as read-only and as unreadable, real paths, once each.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexBox {
    /// Readable, never writable, even under a folder the run may write (more specific than that folder).
    pub read: Vec<String>,
    /// Neither readable nor writable.
    pub deny: Vec<String>,
}

impl CodexBox {
    /// The environment variable the launch hands the box in (JSON).
    pub const ENV: &'static str = "KITH_RUN_BOX";
    /// The environment variables the `codex-network` wrapper reads the profile from (its name, then the TOML table).
    pub const PROFILE_NAME_ENV: &'static str = "KITH_CODEX_PROFILE_NAME";
    pub const PROFILE_ENV: &'static str = "KITH_CODEX_PROFILE";
    /// The environment variable the `codex-network` wrapper reads [`Self::shell_env_flags`] from, one a line.
    pub const SHELL_ENV: &'static str = "KITH_CODEX_SHELL_ENV";

    pub fn to_env(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `None`: not set, or not ours (a run without the box then keeps what it had).
    pub fn from_env(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    /// The profile's name, which codex-acp lists as the session mode `permission-profile:<name>`.
    pub const fn profile_name(network: bool) -> &'static str {
        if network { "kith-network" } else { "kith-box" }
    }

    /// uv's folders for the box's commands, under the agent's own `files/.uv`, which the box already writes. The agent's
    /// folder is the one that holds the role, which `launch::codex_box::build` puts first in `read`; none without it.
    /// Nothing creates or resolves the folder here: uv makes it, and a link an agent plants there widens no entry.
    pub fn uv_env(&self) -> Vec<(&'static str, String)> {
        let agent = self.read.first().and_then(|r| r.strip_suffix("/role"));
        let Some(agent) = agent.filter(|a| !a.is_empty()) else {
            return Vec::new();
        };
        [
            ("UV_CACHE_DIR", "cache"),
            ("UV_TOOL_DIR", "tools"),
            ("UV_TOOL_BIN_DIR", "bin"),
            ("UV_PYTHON_INSTALL_DIR", "python"),
            ("UV_PYTHON_BIN_DIR", "bin"),
        ]
        .map(|(name, dir)| (name, format!("{agent}/files/.uv/{dir}")))
        .into()
    }

    /// [`Self::uv_env`] as codex config (`-c` values). `shell_environment_policy` reaches only the commands codex runs in
    /// its sandbox: the codex process, the adapter and MCP servers run outside it and must never take code from a folder
    /// the box writes. A key a variable, so the owner's own `set` keys stay. TOML escapes a newline: one flag, one line.
    pub fn shell_env_flags(&self) -> Vec<String> {
        self.uv_env()
            .into_iter()
            .map(|(name, path)| {
                let path = toml(&Value::String(path));
                format!("shell_environment_policy.set.{name}={path}")
            })
            .collect()
    }

    /// The codex permission profile: `writes` writable, `read` read-only, `deny` unreadable. A path in two lists is the
    /// stricter one. Network only through codex's managed proxy, never plain `network.enabled` (any Unix socket,
    /// `owner.sock` included); without it the profile has no network key.
    ///
    /// Also writes the owner's `HuggingFace` cache (`launch::codex_box::cache_dirs`), found from `HOME`: every renderer (the
    /// terminal, the one-shot run, the host's ACP path) builds its profile here, and only an owner's run has a box.
    pub fn profile(&self, writes: &[String], network: bool) -> Value {
        let home = std::env::var_os("HOME").filter(|h| !h.is_empty());
        self.profile_in(writes, network, home.as_deref().map(Path::new))
    }

    /// [`Self::profile`] with the user's home given, so a test names its own (`None`: no caches).
    pub fn profile_in(&self, writes: &[String], network: bool, home: Option<&Path>) -> Value {
        let mut fs = Map::new();
        for d in writes {
            fs.insert(d.clone(), Value::from("write"));
        }
        for d in home.map_or_else(Vec::new, |h| cache_dirs(h, &self.deny)) {
            fs.insert(d, Value::from("write"));
        }
        for d in &self.read {
            fs.insert(d.clone(), Value::from("read"));
        }
        for d in &self.deny {
            fs.insert(d.clone(), Value::from("none"));
        }
        let mut profile = json!({"extends": ":workspace", "filesystem": fs});
        if network {
            profile["network"] = json!({"enabled": true, "domains": {"*": "allow"}});
        }
        profile
    }
}
