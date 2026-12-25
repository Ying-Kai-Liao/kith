//! `background_env` end to end: the account a background Claude run gets, asked of a stand-in `kith` that prints what
//! the kernel would for each account.

use super::background_env;
use crate::agent::backups::{ChainEntry, NoAccount};
use crate::hub::Hub;
use crate::remote::identity::Identity;
use crate::store::Store;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The plain launch is the agent's main account, Codex; `--backup ID` is the launch on that account.
const FAKE_KITH: &str = r#"#!/bin/sh
id=codex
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
    async fn new(chain: &[&str]) -> Self {
        let one = crate::remote::account::ONE_AT_A_TIME.lock().await;
        let dir = std::env::temp_dir().join(format!("kith-background-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(crate::service::data_dir().join("background")).unwrap();
        let bin = dir.join("kith");
        std::fs::write(&bin, FAKE_KITH).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "background-test".into(), Identity::load_or_create(&dir).unwrap(), "t".into(), 0);
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = Some(bin);
        let chain = chain.iter().enumerate().map(|(i, id)| entry(id, i == 0)).collect();
        hub.backups.set_chain("house", chain);
        Self { dir, hub, _one: one }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn entry(id: &str, primary: bool) -> ChainEntry {
    let (harness, account) = id.split_once(':').map_or((id, None), |(h, a)| (h, Some(a.to_owned())));
    let kind = if primary { "primary" } else { "subscription" };
    ChainEntry { id: id.into(), harness: Some(harness.into()), account, kind: kind.into(), ready: true, why: None }
}

fn saved() -> Vec<(String, String)> {
    vec![("CLAUDE_CODE_OAUTH_TOKEN".into(), "t".into())]
}

#[tokio::test]
async fn a_codex_first_agent_runs_in_the_background_on_its_claude_account() {
    let rig = Rig::new(&["codex", "claude:main"]).await;
    let (env, _) = background_env(&rig.hub, "house", saved()).await.unwrap();
    assert!(env.contains(&("CLAUDE_CONFIG_DIR".into(), "/m/main".into())), "{env:?}");
    assert!(!env.iter().any(|(k, _)| k == "CLAUDE_CODE_OAUTH_TOKEN"), "{env:?}");
}

#[tokio::test]
async fn a_claude_account_that_is_out_fails_over_to_the_next_one_never_to_codex() {
    let rig = Rig::new(&["claude:a", "codex", "claude:b"]).await;
    rig.hub.backups.mark_out("claude:a", None, crate::agent::backups::RATE_LIMIT);
    let (env, _) = background_env(&rig.hub, "house", saved()).await.unwrap();
    assert!(env.contains(&("CLAUDE_CONFIG_DIR".into(), "/m/b".into())), "{env:?}");
    rig.hub.backups.mark_out("claude:b", None, crate::agent::backups::RATE_LIMIT);
    let e = background_env(&rig.hub, "house", saved()).await.unwrap_err();
    assert!(e.is::<NoAccount>() && e.to_string().contains("claude:b"), "{e:#}");
}

#[tokio::test]
async fn the_default_claude_login_second_keeps_the_saved_keys() {
    let rig = Rig::new(&["codex", "claude"]).await;
    let (env, _) = background_env(&rig.hub, "house", saved()).await.unwrap();
    assert_eq!(env, saved());
}

#[tokio::test]
async fn accounts_not_known_yet_never_give_a_codex_launch_the_saved_keys() {
    let rig = Rig::new(&[]).await;
    let e = background_env(&rig.hub, "house", saved()).await.unwrap_err();
    assert!(e.is::<NoAccount>(), "{e:#}");
}
