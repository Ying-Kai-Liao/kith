//! The box of an owner's codex run that reads other people's text or declares service steps: what its sandbox may
//! not write (`read`: the agent's role, `~/.kith`, the kernel, the store, other agents) and not read (`deny`: files that
//! hold secrets). The launch computes it (`launch::codex_box`); each of the three codex paths builds its permission
//! profile from the same JSON, handed over as `KITH_RUN_BOX`, so none of them can drift from the others.
//! Design 2026-12-07-sandboxed-service-steps, packages A and A2.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The paths a run's sandbox sees as read-only and as unreadable, real paths, once each.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexBox {
    /// Readable, never writable, even under a folder the run may write (more specific than that folder).
    pub read: Vec<String>,
    /// Neither readable nor writable.
    pub deny: Vec<String>,
    /// Writable beyond the run's folders, and not one of them: the owner's tool caches (`launch::codex_box::cache_dirs`).
    /// Kept apart from `dirs` because those are also `--add-dir` workspace roots. An older launch's JSON has none.
    #[serde(default)]
    pub write: Vec<String>,
}

impl CodexBox {
    /// The environment variable the launch hands the box in (JSON).
    pub const ENV: &'static str = "KITH_RUN_BOX";
    /// The environment variables the `codex-network` wrapper reads the profile from (its name, then the TOML table).
    pub const PROFILE_NAME_ENV: &'static str = "KITH_CODEX_PROFILE_NAME";
    pub const PROFILE_ENV: &'static str = "KITH_CODEX_PROFILE";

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

    /// The codex permission profile: `writes` writable, `read` read-only, `deny` unreadable. A path in two lists is the
    /// stricter one. Network only through codex's managed proxy, never plain `network.enabled` (any Unix socket,
    /// `owner.sock` included); without it the profile has no network key.
    pub fn profile(&self, writes: &[String], network: bool) -> Value {
        let mut fs = Map::new();
        for d in writes {
            fs.insert(d.clone(), Value::from("write"));
        }
        for d in &self.write {
            fs.insert(d.clone(), Value::from("write"));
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
