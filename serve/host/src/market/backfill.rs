//! Builds the connector catalog at host start, so an upgraded host offers its connectors without anyone opening
//! Extensions, then asks kith-auth to prune grants whose connector is gone.
//!
//! Only when the catalog is missing (or does not parse): a catalog that exists was already mirrored by `mirror::start`,
//! and any later vault open rebuilds it (`vault::unlock_with`). Rebuilding on every start would read the envelope, and a
//! host that restarts in a loop would wake the key store each time for nothing. A host with nothing installed never
//! unlocks: the vault reads an absent slot as empty without it.
//!
//! The core may not be up yet. A failed try is retried with a growing wait and never deletes anything: `rebuild` reads
//! the vault before it writes, so a failed read leaves the catalog, the service files and every grant as they were.

use super::catalog;
use crate::hub::Hub;
use anyhow::Result;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const FIRST_WAIT: Duration = Duration::from_secs(2);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

pub fn start(hub: &Arc<Hub>) {
    let hub = hub.clone();
    tokio::spawn(async move {
        retry(|| attempt(&hub), FIRST_WAIT, LONGEST_WAIT).await;
        prune().await;
    });
}

async fn attempt(hub: &Arc<Hub>) -> Result<()> {
    if catalog_present(&hub.store) {
        return Ok(());
    }
    // Opens the envelope only when the connectors slot has a value (it rebuilds the catalog itself, but only warns when
    // that fails); the build below is the one whose failure counts.
    super::vault::unlock_if_sealed(hub, "connectors".into()).await?;
    let store = hub.clone();
    tokio::task::spawn_blocking(move || build_if_missing(&store.store)).await?
}

fn catalog_present(store: &crate::store::Store) -> bool {
    matches!(catalog::read(store), Ok(Some(_)))
}

/// Builds the catalog and syncs the mirror unless a catalog is already there. An error leaves everything as it was.
pub(crate) fn build_if_missing(store: &crate::store::Store) -> Result<()> {
    if catalog_present(store) {
        return Ok(());
    }
    catalog::rebuild(store)
}

/// Runs `attempt` until it succeeds, waiting `first`, then double, up to `longest`. Logs when the state changes (first
/// failure, a different failure, recovery), not on every try.
async fn retry<F, Fut>(mut attempt: F, first: Duration, longest: Duration)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let mut wait = first;
    let mut last: Option<String> = None;
    loop {
        match attempt().await {
            Ok(()) => {
                if last.is_some() {
                    tracing::info!("the connector catalog is built");
                }
                return;
            }
            Err(error) => {
                let said = format!("{error:#}");
                if last.as_deref() != Some(said.as_str()) {
                    tracing::warn!(error = said, "couldn't build the connector catalog yet; trying again");
                    last = Some(said);
                }
            }
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(longest);
    }
}

async fn prune() {
    let Some(bin) = crate::remote::account::bin().await else {
        tracing::debug!("no kith-auth to prune connector grants with");
        return;
    };
    prune_with(&bin).await;
}

/// `kith-auth connectors prune --json`, once. A kith-auth without the verb is expected until it ships; anything else is
/// a warning, never retried.
pub(crate) async fn prune_with(bin: &Path) {
    match crate::remote::account::run(bin, &["connectors", "prune", "--json"]).await {
        Ok(out) => tracing::info!(report = out.trim(), "pruned grants of connectors that are gone"),
        Err(error) => {
            let said = format!("{error:#}");
            if verb_missing(&said) {
                tracing::debug!(error = said, "kith-auth has no `connectors prune` yet");
            } else {
                tracing::warn!(error = said, "couldn't prune connector grants");
            }
        }
    }
}

/// Whether kith-auth's failure means it has no `connectors prune`. The Rust kith-auth reads an unknown verb as an agent
/// name ("no agent 'prune'") and may say nothing at all.
fn verb_missing(said: &str) -> bool {
    let lower = said.to_lowercase();
    let missing = ["unknown", "usage", "unrecognized", "invalid choice", "no such", "no agent"];
    lower.trim().is_empty() || missing.iter().any(|w| lower.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockExt as _;
    use crate::market::{Connector, catalog::tests::store, save_connectors};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn connector(id: &str) -> Connector {
        Connector {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            registry_name: None,
            command: Some("npx".into()),
            args: vec![],
            env: std::collections::BTreeMap::default(),
            url: None,
            headers: std::collections::BTreeMap::default(),
            oauth: None,
            secret_args: None,
            migrated: false,
            migrated_inc: None,
            optional_keys: std::collections::BTreeSet::new(),
            track: crate::market::Track::default(),
        }
    }

    #[tokio::test]
    async fn a_core_that_comes_up_later_gets_the_catalog_and_nothing_is_lost_meanwhile() {
        let (store, link) = store();
        save_connectors(&store, &[connector("files")]).unwrap();
        *link.refuse.locked() = Some("the core is not running".into());
        let tries = AtomicUsize::new(0);
        retry(
            || {
                let n = tries.fetch_add(1, Ordering::SeqCst);
                if n == 2 {
                    *link.refuse.locked() = None;
                }
                let done = build_if_missing(&store);
                if n < 2 {
                    assert!(done.is_err());
                    assert_eq!(catalog::read(&store).unwrap(), None, "a failed try writes nothing");
                }
                async move { done }
            },
            Duration::from_millis(1),
            Duration::from_millis(4),
        )
        .await;
        assert_eq!(tries.load(Ordering::SeqCst), 3);
        assert_eq!(catalog::read(&store).unwrap().unwrap()[0].id, "files");
    }

    #[test]
    fn a_vault_read_that_fails_deletes_no_catalog_row() {
        let (store, link) = store();
        save_connectors(&store, &[connector("files")]).unwrap();
        catalog::write(&store, &[connector("files")]).unwrap();
        let before = catalog::read(&store).unwrap();
        *link.refuse.locked() = Some("locked".into());
        // A catalog that is there is left alone without reading the vault.
        build_if_missing(&store).unwrap();
        // A catalog that does not parse is rebuilt, but a failed read keeps the row as it was.
        store.kv_set("connectors.catalog", "{broken").unwrap();
        assert!(build_if_missing(&store).is_err());
        assert_eq!(store.kv_read("connectors.catalog").unwrap().as_deref(), Some("{broken"));
        *link.refuse.locked() = None;
        build_if_missing(&store).unwrap();
        assert_eq!(catalog::read(&store).unwrap(), before);
    }

    #[test]
    fn nothing_installed_gives_an_empty_catalog_after_a_good_read() {
        let (store, _) = store();
        build_if_missing(&store).unwrap();
        assert_eq!(catalog::read(&store).unwrap(), Some(Vec::new()));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_kith_auth_without_the_prune_verb_is_tolerated() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("kith-prune-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("kith-auth");
        std::fs::write(&bin, "#!/bin/sh\necho 'usage: kith-auth <verb>: unknown verb connectors' >&2\nexit 2\n")
            .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        prune_with(&bin).await;
        assert!(verb_missing("kith-auth: no agent 'prune' (kith ls)"));
        assert!(verb_missing(""));
        assert!(!verb_missing("permission denied writing grants"));
        // A missing binary is a warning, not a panic.
        prune_with(&dir.join("absent")).await;
        std::fs::remove_dir_all(dir).unwrap();
    }
}
