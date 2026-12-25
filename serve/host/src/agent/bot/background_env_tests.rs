//! `background_env` end to end: the account a background Claude run gets, over a settings file of its own and a
//! stand-in `kith` that prints what the kernel would for each account.

use super::hq::background_env_in;
use crate::agent::backups::{ChainEntry, NoAccount, RATE_LIMIT};
use crate::hub::Hub;
use crate::remote::identity::Identity;
use crate::store::Store;
use kith_kernel::paths::Paths;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The plain launch is the agent's main account, `$D/main`; `--backup ID` is the launch on that account; `account
/// list` is `$D/rows.json`.
const FAKE_KITH: &str = r#"#!/bin/sh
D="$(dirname "$0")"
if [ "$1 $2" = "account list" ]; then cat "$D/rows.json"; exit; fi
id=$(cat "$D/main")
while [ $# -gt 0 ]; do [ "$1" = --backup ] && id=$2; shift; done
case "$id" in
  codex) h=codex; env='"KITH_ACCOUNT":""' ;;
  claude) h=claude; env='"KITH_ACCOUNT":""' ;;
  claude:*) h=claude; n=${id#claude:}
    env="\"KITH_ACCOUNT\":\"$n\",\"KITH_ACCOUNT_VAR\":\"CLAUDE_CONFIG_DIR\",\"CLAUDE_CONFIG_DIR\":\"/m/$n\"" ;;
  *) exit 1 ;;
esac
printf '{"version":1,"agent":"house","agent_version":"1","harness":"%s","cwd":"","env":{"KITH_OWNER":"1","KITH_ACCOUNT_ID":"%s",%s},"system_prompt":"","mcp_servers":{},"add_dirs":[],"allowed_tools":[],"disable_slash_commands":false,"cost_tag":{"agent":"house","version":"1","via":"serve"}}\n' "$h" "$id" "$env"
"#;

struct Rig {
    dir: PathBuf,
    hub: Arc<Hub>,
    _one: tokio::sync::MutexGuard<'static, ()>,
}

impl Rig {
    /// Agent `house` on `harness`, its chain as read (the first is its main account). One rig at a time: drop the
    /// last before the next.
    async fn new(harness: &str, chain: &[&str]) -> Self {
        let one = crate::remote::account::ONE_AT_A_TIME.lock().await;
        let dir = std::env::temp_dir().join(format!("kith-background-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("machine")).unwrap();
        std::fs::create_dir_all(dir.join("agents/house")).unwrap();
        std::fs::write(dir.join("agents/house/agent.md"), format!("---\nharness: {harness}\n---\n")).unwrap();
        std::fs::create_dir_all(crate::service::data_dir().join("background")).unwrap();
        // Marks an earlier test saved.
        let _ = std::fs::remove_file(crate::service::data_dir().join("backups.json"));
        let bin = dir.join("kith");
        std::fs::write(&bin, FAKE_KITH).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("main"), chain.first().copied().unwrap_or(harness)).unwrap();
        std::fs::write(dir.join("rows.json"), "[]").unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "background-test".into(), Identity::load_or_create(&dir).unwrap(), "t".into(), 0);
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = Some(bin);
        let chain = chain.iter().enumerate().map(|(i, id)| entry(id, i == 0)).collect();
        hub.backups.set_chain("house", chain);
        Self { dir, hub, _one: one }
    }

    fn settings(self, settings: &Value) -> Self {
        std::fs::write(self.dir.join("machine/settings.json"), settings.to_string()).unwrap();
        self
    }

    /// What `kith account list` says: `(id, status)`.
    fn rows(self, rows: &[(&str, &str)]) -> Self {
        let until = self.hub.backups.now() + 600;
        let rows: Vec<Value> = rows
            .iter()
            .map(|(id, status)| {
                let (harness, account) = id.split_once(':').map_or((*id, None), |(h, a)| (h, Some(a)));
                json!({"id": id, "harness": harness, "account": account, "kind": "subscription", "status": status,
                    "out_until": until, "reason": "rate_limit"})
            })
            .collect();
        std::fs::write(self.dir.join("rows.json"), Value::from(rows).to_string()).unwrap();
        self
    }

    async fn run(&self) -> anyhow::Result<Vec<(String, String)>> {
        let at = |name: &str| self.dir.join(name);
        let folders = Paths {
            home: at("home"),
            state: at("state"),
            agents: at("agents"),
            home_real: at("home"),
            state_real: at("state"),
            agents_real: at("agents"),
            machine: at("machine"),
            secrets: at("secrets"),
            logs: at("logs"),
            cache: at("cache"),
            store: at("store"),
        };
        background_env_in(&self.hub, "house", saved(), folders).await.map(|(env, _)| env)
    }

    /// The account folder the run is on; `default` for the default login with the saved keys.
    async fn on(&self) -> String {
        let env = self.run().await.unwrap();
        if env == saved() {
            return "default".into();
        }
        assert!(!env.iter().any(|(k, _)| k == "CLAUDE_CODE_OAUTH_TOKEN"), "{env:?}");
        env.iter().find(|(k, _)| k == "CLAUDE_CONFIG_DIR").map(|(_, v)| v.clone()).unwrap_or_default()
    }

    async fn refused(&self) -> String {
        let e = self.run().await.unwrap_err();
        assert!(e.is::<NoAccount>(), "{e:#}");
        let text = e.to_string();
        assert!(!text.contains(['\\', '\n']) && !text.contains("  "), "{text:?}");
        text
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn entry(id: &str, primary: bool) -> ChainEntry {
    let kind = if primary { "primary" } else { "subscription" };
    let harness = Some(id.split(':').next().unwrap_or_default().to_owned());
    ChainEntry { harness, kind: kind.into(), ..ChainEntry::unread(id) }
}

fn saved() -> Vec<(String, String)> {
    vec![("CLAUDE_CODE_OAUTH_TOKEN".into(), "t".into())]
}

fn shared(ids: &[&str]) -> Value {
    json!({"accounts": ids})
}

fn pinned(set: &[&str], only: bool) -> Value {
    json!({"accounts": set, "agents": {"house": {"pin": {"id": "codex", "only": only}}}})
}

#[tokio::test]
async fn a_codex_agent_runs_in_the_background_on_the_shared_sets_claude_account() {
    let rig = Rig::new("codex", &["codex"]).await.settings(&shared(&["codex", "claude:main"]));
    assert_eq!(rig.on().await, "/m/main");
    assert_eq!(rig.hub.backups.known_chain("house").unwrap().len(), 1, "turns never see it");
}

#[tokio::test]
async fn a_codex_first_chain_runs_on_its_claude_account() {
    let rig = Rig::new("codex", &["codex", "claude:main"])
        .await
        .settings(&json!({"agents": {"house": {"accounts": ["codex", "claude:main"]}}}));
    assert_eq!(rig.on().await, "/m/main");
}

#[tokio::test]
async fn a_shared_account_that_is_signed_out_or_out_in_the_kernel_is_passed_over() {
    for status in ["signed_out", "out"] {
        let rig = Rig::new("codex", &["codex"])
            .await
            .settings(&shared(&["codex", "claude:a", "claude:b"]))
            .rows(&[("claude:a", status), ("claude:b", "ready")]);
        assert_eq!(rig.on().await, "/m/b", "{status}");
    }
}

#[tokio::test]
async fn a_claude_account_that_is_out_fails_over_to_the_next_one_never_to_codex() {
    let rig = Rig::new("claude", &["claude:a", "codex", "claude:b"]).await.settings(&shared(&["claude:a", "claude:b"]));
    rig.hub.backups.mark_out("claude:a", None, RATE_LIMIT);
    assert_eq!(rig.on().await, "/m/b");
    rig.hub.backups.mark_out("claude:b", None, RATE_LIMIT);
    assert!(rig.refused().await.contains("claude:b"));
}

#[tokio::test]
async fn with_nothing_configured_the_default_claude_login_runs_whatever_the_agents_harness() {
    for chain in [&["codex"][..], &[]] {
        let rig = Rig::new("codex", chain).await;
        assert_eq!(rig.on().await, "default", "{chain:?}");
    }
    // Signed out, it is still tried: the refusal names the fix.
    let rig = Rig::new("codex", &["codex"]).await.rows(&[("claude", "signed_out")]);
    assert_eq!(rig.on().await, "default");
    drop(rig);
    let rig = Rig::new("claude", &["claude"]).await;
    assert_eq!(rig.on().await, "default");
}

#[tokio::test]
async fn the_default_claude_login_that_is_out_is_not_run() {
    let rig = Rig::new("codex", &["codex"]).await;
    rig.hub.backups.mark_out("claude", None, RATE_LIMIT);
    assert!(rig.refused().await.contains("claude (hit a usage limit"));
    drop(rig);
    let rig = Rig::new("codex", &["codex"]).await.rows(&[("claude", "out")]);
    assert!(rig.refused().await.contains("claude (back in"));
}

#[tokio::test]
async fn a_preferred_codex_pin_does_not_exclude_claude_and_an_only_pin_does() {
    let rig = Rig::new("codex", &["codex"]).await.settings(&pinned(&["codex", "claude:main"], false));
    assert_eq!(rig.on().await, "/m/main");
    let no_set = json!({"agents": {"house": {"pin": {"id": "codex", "only": false}}}});
    drop(rig);
    let rig = Rig::new("codex", &["codex"]).await.settings(&no_set);
    assert_eq!(rig.on().await, "default");
    drop(rig);
    let rig = Rig::new("codex", &["codex"]).await.settings(&pinned(&["codex", "claude:main"], true));
    assert!(rig.refused().await.contains("no Claude account"));
}

#[tokio::test]
async fn a_set_without_a_claude_account_for_the_agent_is_an_error() {
    let own = json!({"accounts": ["claude:main"], "agents": {"house": {"accounts": ["codex"]}}});
    let empty = json!({"accounts": ["claude:main"], "agents": {"house": {"accounts": []}}});
    // The older shape of an agent's own account.
    let old = json!({"agents": {"house": {"account": "codex"}}});
    for settings in [own, empty, old, shared(&["codex"])] {
        for chain in [&["codex"][..], &[]] {
            let rig = Rig::new("codex", chain).await.settings(&settings);
            assert!(rig.refused().await.contains("no Claude account"), "{settings} {chain:?}");
        }
    }
    // A Claude agent's own list counts too, though its turns fall back on the set.
    let own = json!({"accounts": ["claude:main"], "agents": {"house": {"accounts": ["codex"]}}});
    let rig = Rig::new("claude", &["claude:main", "codex"]).await.settings(&own);
    assert!(rig.refused().await.contains("no Claude account"));
}

#[tokio::test]
async fn a_settings_file_that_cannot_be_used_adds_no_account() {
    for chain in [&["codex"][..], &[]] {
        let rig = Rig::new("codex", chain).await;
        std::fs::write(rig.dir.join("machine/settings.json"), "{").unwrap();
        rig.refused().await;
    }
    let rig = Rig::new("codex", &["codex", "claude:main"]).await;
    std::fs::write(rig.dir.join("machine/settings.json"), "{").unwrap();
    assert_eq!(rig.on().await, "/m/main", "the chain's own are still used");
}
