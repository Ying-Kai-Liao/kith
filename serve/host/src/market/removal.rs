//! Removing a connector takes every agent's access with it, and its id is never used again (plan F3, model
//! `AccountGrants.tla`).
//!
//! The order is: read who holds it, let each go (one that can't be let go refuses the remove and names the agent), write
//! the tombstone and delete the row, then read the holders again and let go of any that connected meanwhile. A connect
//! that saw the service file before the delete can still land after the second read. Until the core can close a
//! connector (R-live) the answer is the tombstone: a removed id is never handed out again (`connector_id`), so such a
//! late grant points at a service that no longer exists, which `mcp-config` skips with a note, and a reinstall of the
//! same server gets a fresh id with no agents (I5). Tombstones are never removed.
//!
//! A crash between the steps leaves a connector nobody holds, or a tombstone with the row still there; both are safe.
//! A read that fails never deletes anything (I4).

use super::{connectors, update_connectors};
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The host store's key of the removed ids. Not a catalog field: the catalog is rewritten from the vault on every update.
const KEY: &str = "connectors.removed";

#[derive(Serialize, Deserialize)]
struct Tombstone {
    id: String,
    /// Milliseconds since the epoch.
    at: i64,
}

fn read(store: &Store) -> Result<Vec<Tombstone>> {
    match store.kv_read(KEY)? {
        None => Ok(Vec::new()),
        Some(raw) => serde_json::from_str(&raw).context("the list of removed connectors can't be read"),
    }
}

/// Every id a removed connector had. A read that fails is an error: a caller must not hand out an id on a guess.
pub(super) fn removed_ids(store: &Store) -> Result<Vec<String>> {
    Ok(read(store)?.into_iter().map(|t| t.id).collect())
}

/// Keeps `id` as removed for good. Called under the connector lock (see [`update_connectors`]), so two writers never
/// replace each other's list.
pub(super) fn tombstone(store: &Store, id: &str) -> Result<()> {
    let mut all = read(store)?;
    if all.iter().any(|t| t.id == id) {
        return Ok(());
    }
    all.push(Tombstone { id: id.to_owned(), at: crate::store::now_ms() });
    store.kv_set(KEY, &serde_json::to_string(&all)?)
}

/// Who holds a connector, and how to let one go. The real one asks kith-auth; the tests stand in for it.
pub trait Grants {
    /// Every grant row that holds `connector`: agents, `agent@person` rows and retired agents' rows.
    async fn holders(&self, connector: &str) -> Result<Vec<String>>;
    /// Lets `row` go of `connector`. Letting go of what it doesn't hold is fine.
    async fn disconnect(&self, row: &str, connector: &str) -> Result<()>;
}

/// kith-auth, which routes to the core when the Mac runs on it. `kith <agent> disconnect` is this same verb; it is
/// called here directly because the CLI's agent argument refuses an `agent@person` row.
pub struct AuthCli;

async fn auth_bin() -> Result<std::path::PathBuf> {
    crate::remote::account::bin().await.ok_or_else(|| anyhow!("kith-auth isn't available on this computer"))
}

impl Grants for AuthCli {
    async fn holders(&self, connector: &str) -> Result<Vec<String>> {
        let bin = auth_bin().await?;
        let out = crate::remote::account::run(&bin, &["holders", connector, "--all", "--json"]).await?;
        let rows: Value = serde_json::from_str(out.trim()).context("kith-auth didn't print JSON")?;
        let rows = rows.as_array().ok_or_else(|| anyhow!("kith-auth didn't print a list"))?;
        rows.iter()
            .map(|r| {
                r["agent"].as_str().map(str::to_owned).ok_or_else(|| anyhow!("kith-auth printed a row with no agent"))
            })
            .collect()
    }

    async fn disconnect(&self, row: &str, connector: &str) -> Result<()> {
        let bin = auth_bin().await?;
        crate::remote::account::run(&bin, &["disconnect", row, connector, "--json"]).await.map(drop)
    }
}

/// Removes the connector `id` and every grant of it. Not installed (a second remove): nothing to do, and no error.
pub async fn remove(store: &Store, id: &str, grants: &impl Grants) -> Result<()> {
    if !connectors(store)?.iter().any(|c| c.id == id) {
        // A remove that crashed after its tombstone leaves only this to clean up: best effort, never an error.
        if removed_ids(store)?.iter().any(|r| r == id)
            && let Err(e) = release_all(grants, id).await
        {
            tracing::warn!(connector = id, error = format!("{e:#}"), "couldn't clear what a removed connector left");
        }
        return Ok(());
    }
    // 1 and 2: nothing is deleted while anyone still holds it, or while who holds it can't be read.
    release_all(grants, id).await.map_err(|e| anyhow!("Couldn't remove {id}: {e:#} Nothing was removed."))?;
    // 3: the tombstone first, then the row (vault, catalog, mirror).
    update_connectors(store, |all| {
        if all.iter().any(|c| c.id == id) {
            tombstone(store, id)?;
            all.retain(|c| c.id != id);
        }
        Ok(())
    })?;
    // 4: a grant made between the read and the delete. The id is tombstoned, so one that still slips in later points at a
    // service that no longer exists.
    if let Err(e) = release_late(grants, id).await {
        tracing::warn!(connector = id, error = format!("{e:#}"), "a removed connector may still be granted");
    }
    Ok(())
}

/// Steps 1 and 2: each holder let go; the first that can't be refuses the remove.
async fn release_all(grants: &impl Grants, id: &str) -> Result<()> {
    let holders = grants.holders(id).await.map_err(|e| anyhow!("Kith couldn't read who uses it ({e:#})."))?;
    for row in holders {
        if let Err(e) = grants.disconnect(&row, id).await {
            bail!("{row} still has it and couldn't be disconnected ({e:#}).");
        }
    }
    Ok(())
}

/// Step 4: whoever holds it now is let go, each logged.
async fn release_late(grants: &impl Grants, id: &str) -> Result<()> {
    let mut failed = Vec::new();
    for row in grants.holders(id).await? {
        tracing::warn!(
            connector = id,
            agent = row,
            "a grant of a removed connector appeared meanwhile; disconnecting it"
        );
        if let Err(e) = grants.disconnect(&row, id).await {
            failed.push(format!("{row}: {e:#}"));
        }
    }
    if failed.is_empty() { Ok(()) } else { bail!("couldn't disconnect {}", failed.join("; ")) }
}

#[cfg(test)]
#[allow(clippy::unused_async_trait_impl)] // the fake grants have nothing to wait for
mod tests {
    use super::super::{Connector, add_connector, connector_id, save_connectors};
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    fn store() -> Store {
        let (vault, _) = crate::market::vault::memory::open_vault();
        let mut store = Store::open(std::path::Path::new(":memory:")).expect("store");
        store.vault = vault;
        store
    }

    fn connector(id: &str, name: &str) -> Connector {
        Connector {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            registry_name: None,
            command: Some("npx".into()),
            args: vec![],
            env: BTreeMap::new(),
            url: None,
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: None,
            migrated: false,
            track: crate::market::Track::default(),
        }
    }

    /// The grants as kith-auth keeps them: (row, connector). `late` rows connect on the second read of the holders, as a
    /// connect that saw the service file before the delete would. `stuck` is a row whose disconnect fails.
    #[derive(Default)]
    struct Fake {
        held: Mutex<Vec<(String, String)>>,
        late: Mutex<Vec<(String, String)>>,
        reads: Mutex<u32>,
        stuck: Option<String>,
        unreadable: bool,
    }

    impl Fake {
        fn holding(rows: &[(&str, &str)]) -> Self {
            Self { held: Mutex::new(rows.iter().map(|(a, c)| ((*a).into(), (*c).into())).collect()), ..Self::default() }
        }
        fn of(&self, id: &str) -> Vec<String> {
            self.held.lock().unwrap().iter().filter(|(_, c)| c == id).map(|(a, _)| a.clone()).collect()
        }
    }

    impl Grants for Fake {
        async fn holders(&self, connector: &str) -> Result<Vec<String>> {
            if self.unreadable {
                bail!("Kith's core isn't answering");
            }
            let mut reads = self.reads.lock().unwrap();
            *reads += 1;
            if *reads == 2 {
                let late = std::mem::take(&mut *self.late.lock().unwrap());
                self.held.lock().unwrap().extend(late);
            }
            drop(reads);
            Ok(self.of(connector))
        }
        async fn disconnect(&self, row: &str, connector: &str) -> Result<()> {
            if self.stuck.as_deref() == Some(row) {
                bail!("the core said no");
            }
            self.held.lock().unwrap().retain(|(a, c)| !(a == row && c == connector));
            Ok(())
        }
    }

    fn install(store: &Store, name: &str) -> String {
        add_connector(store, connector("", name)).expect("add")["id"].as_str().expect("id").to_owned()
    }

    #[tokio::test]
    async fn removing_a_connector_two_agents_hold_leaves_no_grant() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::holding(&[("nova", &id), ("house@sam", &id), ("ghost", "other")]);
        remove(&store, &id, &grants).await.expect("removed");
        assert!(grants.of(&id).is_empty(), "no grant is left, retired agents' and agent@person rows included");
        assert_eq!(grants.of("other"), ["ghost"], "another connector's grants stay");
        assert_eq!(connectors(&store).unwrap().len(), 0);
        assert_eq!(removed_ids(&store).unwrap(), [id]);
    }

    #[tokio::test]
    async fn a_reinstall_gets_a_new_id_and_no_agents() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::holding(&[("nova", &id)]);
        remove(&store, &id, &grants).await.expect("removed");
        let again = install(&store, "Notion");
        assert_ne!(again, id, "a removed id is never used again");
        assert_eq!(again, "notion-2");
        assert_eq!(grants.of(&again), Vec::<String>::new());
        // And a grant that landed late on the old id doesn't follow the reinstall.
        grants.held.lock().unwrap().push(("nova".into(), id.clone()));
        assert_eq!(grants.of(&again), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_failed_disconnect_refuses_and_keeps_the_row() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake { stuck: Some("sam".into()), ..Fake::holding(&[("nova", &id), ("sam", &id)]) };
        let e = remove(&store, &id, &grants).await.expect_err("refused");
        assert!(format!("{e:#}").contains("sam"), "names the agent: {e:#}");
        assert_eq!(connectors(&store).unwrap().len(), 1, "the row stays");
        assert!(removed_ids(&store).unwrap().is_empty(), "no tombstone yet");
        let again = remove(&store, &id, &grants).await;
        assert!(again.is_err(), "still refused while it is stuck");
    }

    #[tokio::test]
    async fn a_holders_read_that_fails_deletes_nothing() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake { unreadable: true, ..Fake::holding(&[("nova", &id)]) };
        let e = remove(&store, &id, &grants).await.expect_err("refused");
        assert!(format!("{e:#}").contains("core isn't answering"), "{e:#}");
        assert_eq!(connectors(&store).unwrap().len(), 1);
        assert_eq!(grants.of(&id), ["nova"]);
    }

    #[tokio::test]
    async fn a_connect_that_lands_after_the_delete_is_cleared() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::holding(&[("nova", &id)]);
        grants.late.lock().unwrap().push(("sam".into(), id.clone()));
        remove(&store, &id, &grants).await.expect("removed");
        assert!(grants.of(&id).is_empty(), "the late connect was cleared by the re-check");
    }

    #[tokio::test]
    async fn a_second_remove_is_not_an_error() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::holding(&[("nova", &id)]);
        remove(&store, &id, &grants).await.expect("removed");
        remove(&store, &id, &grants).await.expect("not installed, no error");
        remove(&store, "never-was", &Fake { unreadable: true, ..Fake::default() }).await.expect("unknown id");
    }

    #[test]
    fn a_tombstoned_id_is_skipped_by_connector_id() {
        let store = store();
        save_connectors(&store, &[connector("notion-3", "Other")]).unwrap();
        tombstone(&store, "notion").unwrap();
        tombstone(&store, "notion-2").unwrap();
        tombstone(&store, "notion").unwrap();
        assert_eq!(removed_ids(&store).unwrap().len(), 2, "one entry per id");
        let all = connectors(&store).unwrap();
        assert_eq!(connector_id(&store, "Notion", &all).unwrap(), "notion-4");
    }

    #[test]
    fn the_catalog_rebuild_leaves_the_tombstones_alone() {
        let store = store();
        tombstone(&store, "notion").unwrap();
        let raw = store.kv_read(KEY).unwrap();
        crate::market::catalog::rebuild(&store).unwrap();
        assert_eq!(store.kv_read(KEY).unwrap(), raw, "rebuild neither rewrites nor drops the list");
        save_connectors(&store, &[connector("files", "Files")]).unwrap();
        crate::market::catalog::rebuild(&store).unwrap();
        assert_eq!(removed_ids(&store).unwrap(), ["notion"]);
    }

    #[test]
    fn a_tombstone_that_cant_be_read_refuses_an_id() {
        let store = store();
        store.kv_set(KEY, "not json").unwrap();
        assert!(connector_id(&store, "Notion", &[]).is_err(), "no id is handed out on a guess");
    }

    #[tokio::test]
    async fn the_custom_add_skips_a_removed_id() {
        let store = store();
        let id = install(&store, "Notion");
        remove(&store, &id, &Fake::default()).await.expect("removed");
        let body = serde_json::json!({"name": "Notion", "command": "npx", "args": ["x"]});
        let added = crate::market::add_custom_connector(&store, &body).await.expect("added");
        assert_eq!(added["id"], "notion-2");
    }

    #[tokio::test]
    async fn an_import_skips_a_removed_id() {
        let store = store();
        let id = install(&store, "Notion");
        remove(&store, &id, &Fake::default()).await.expect("removed");
        let config = r#"{"mcpServers": {"Notion": {"command": "npx", "args": ["x"]}}}"#;
        let added = crate::market::import_connectors(&store, config).await.expect("imported");
        assert_eq!(added["items"][0]["id"], "notion-2", "{added}");
    }

    #[test]
    fn the_registry_install_picks_its_id_through_connector_id() {
        // `install_connector` calls `connector_id(store, title, all)`, the same function this checks; it needs the network.
        let store = store();
        tombstone(&store, "notion").unwrap();
        assert_eq!(connector_id(&store, "Notion", &[]).unwrap(), "notion-2");
    }
}
