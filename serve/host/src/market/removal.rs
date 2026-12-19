//! Removing a connector closes it in the core first, then purges every account's Keychain items, then drops them, and only
//! then deletes the row (plan F3 and O5a, model `AccountGrants.tla`, rule R-live).
//!
//! The order is: (1) `close`: the core marks the connector as being removed and drops every grant of it in one step, so a
//! connect, a `set` or a re-point that arrives later is refused, which also closes F3's late-connect residual; (2) `purge`:
//! each account's own Keychain items go; (3) `drop`: the accounts' references go; (4) the tombstone and the row (vault,
//! catalog, mirror). The mark is never reopened for a tombstoned id, and a removed id is never used again (`connector_id`),
//! which is what the model relies on. `people.secretReopen` is never called for a tombstoned id.
//!
//! Every step is safe to repeat. A crash between steps leaves a connector that nobody holds and that can't be connected,
//! still listed; the next remove runs all four again and finishes. A step that fails (the core is down, the Keychain
//! doesn't let go) refuses the remove and names what failed; nothing is deleted before the close, and the row stays until
//! the three before it are done. A read or write that fails never deletes anything (I4).

use super::{connectors, update_connectors};
use crate::LockExt;
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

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

/// The three steps that take a connector's accounts away, in order. The real one asks kith-auth (which routes to the core
/// when the Mac runs on it); the tests stand in for it. Each step is safe to repeat.
pub trait Accounts {
    /// Marks the connector as being removed and drops every grant of it (agents, `agent@person` rows, retired agents').
    async fn close(&self, connector: &str) -> Result<()>;
    /// Deletes each account's own Keychain items. Refused by kith-auth unless the connector is closed.
    async fn purge(&self, connector: &str) -> Result<()>;
    /// Removes the accounts' references. The close mark stays.
    async fn drop_accounts(&self, connector: &str) -> Result<()>;
}

/// kith-auth `connector close|purge|drop`: its own verbs (and not `accounts --rm`, which is one account at a time and
/// would leave a connect free to add another between two of them). No value is on any argv or in any answer.
pub struct AuthCli;

async fn auth_bin() -> Result<std::path::PathBuf> {
    crate::remote::account::bin().await.ok_or_else(|| anyhow!("kith-auth isn't available on this computer"))
}

async fn step(verb: &str, connector: &str) -> Result<()> {
    let bin = auth_bin().await?;
    crate::remote::account::run(&bin, &["connector", verb, connector]).await.map(drop)
}

impl Accounts for AuthCli {
    async fn close(&self, connector: &str) -> Result<()> {
        step("close", connector).await
    }

    async fn purge(&self, connector: &str) -> Result<()> {
        step("purge", connector).await
    }

    async fn drop_accounts(&self, connector: &str) -> Result<()> {
        step("drop", connector).await
    }
}

/// Removes the connector `id` and everything of it. Not installed (a second remove): nothing to do, and no error.
pub async fn remove(store: &Store, id: &str, accounts: &impl Accounts) -> Result<()> {
    if !connectors(store)?.iter().any(|c| c.id == id) {
        // A remove that crashed after its tombstone leaves only this to clean up: best effort, never an error.
        if removed_ids(store)?.iter().any(|r| r == id)
            && let Err((_, e)) = take_accounts(accounts, id).await
        {
            tracing::warn!(connector = id, error = format!("{e:#}"), "couldn't clear what a removed connector left");
        }
        return Ok(());
    }
    // 1 to 3: nothing is deleted before the core has closed it, and the row stays while any step is undone.
    if let Err((partly, e)) = take_accounts(accounts, id).await {
        // The detail (the step, kith-auth's words) is for host.log; a person reads the connector's name and nothing else.
        tracing::warn!(connector = id, partly, error = format!("{e:#}"), "couldn't remove a connector");
        let name = connectors(store)?.into_iter().find(|c| c.id == id).map(|c| c.name).filter(|n| !n.is_empty());
        let name = name.unwrap_or_else(|| super::composio::title_case(id));
        bail!(
            "{}",
            if partly { format!("Couldn't finish removing {name}.") } else { format!("Couldn't remove {name}.") }
        );
    }
    // 4: the tombstone first, then the row (vault, catalog, mirror).
    update_connectors(store, |all| {
        if all.iter().any(|c| c.id == id) {
            tombstone(store, id)?;
            all.retain(|c| c.id != id);
        }
        Ok(())
    })
}

/// Who holds a connector and the taking back of one grant row. The real one asks kith-auth; the tests stand in for it.
pub trait Grants {
    /// Every grant row that holds `connector`: agents, `agent@person` rows and retired agents' rows (`holders --all`).
    async fn holders(&self, connector: &str) -> Result<Vec<String>>;
    /// Takes `connector` from one row. A row that holds nothing is not an error.
    async fn release(&self, row: &str, connector: &str) -> Result<()>;
}

impl Grants for AuthCli {
    async fn holders(&self, connector: &str) -> Result<Vec<String>> {
        let bin = auth_bin().await?;
        let out = crate::remote::account::run(&bin, &["holders", connector, "--all", "--json"]).await?;
        let rows: Vec<serde_json::Value> = serde_json::from_str(&out).context("kith-auth's holders can't be read")?;
        Ok(rows.iter().filter_map(|r| r["agent"].as_str().map(str::to_owned)).collect())
    }

    async fn release(&self, row: &str, connector: &str) -> Result<()> {
        let bin = auth_bin().await?;
        crate::remote::account::run(&bin, &["disconnect", row, connector, "--json"]).await.map(drop)
    }
}

// MARK: Composio apps

/// The host store's key of the Composio apps whose grants are still owed a release: ids `composio-<toolkit>`.
const OWED: &str = "composio.release_owed";

/// The host store's key of each Composio app's removal generation (`{id: n}`), raised by [`mark_owed`] in the same locked step
/// as the mark. A connect card's settle (cards/connect.rs) reads it before and after it grants, under the same lock: a moved
/// generation means a removal ran in between, whose release may already have read the holders (verification/connect-settle).
const GEN: &str = "composio.generation";

fn generations(store: &Store) -> Result<std::collections::BTreeMap<String, i64>> {
    match store.kv_read(GEN)? {
        None => Ok(std::collections::BTreeMap::new()),
        Some(raw) => serde_json::from_str(&raw).context("the Composio removal generations can't be read"),
    }
}

/// How many times `id` has been marked owed. Call it under the connector lock to compare with a check of [`owed`].
pub(crate) fn generation(store: &Store, id: &str) -> Result<i64> {
    Ok(generations(store)?.get(id).copied().unwrap_or(0))
}

/// The apps marked owed. A read that fails is an error: a caller must not clear or hide on a guess.
pub(crate) fn owed(store: &Store) -> Result<Vec<String>> {
    match store.kv_read(OWED)? {
        None => Ok(Vec::new()),
        Some(raw) => serde_json::from_str(&raw).context("the list of Composio apps to release can't be read"),
    }
}

/// Marks `ids` owed (under the connector lock) and takes them out of the catalog and the mirror, so nothing can connect
/// them while their grants are being taken back. Only [`clear_owed`] ends a mark. Returns the ids this call newly marked:
/// one already marked belongs to an earlier release that is not done, and only that release's settle may end it.
pub(crate) fn mark_owed(store: &Store, ids: &[String]) -> Result<Vec<String>> {
    let _guard = store.connector_lock.locked();
    let mut all = owed(store)?;
    let mut gens = generations(store)?;
    let mut added = Vec::new();
    for id in ids {
        // Every mark is a removal a settle that started earlier did not see, an app already owed included.
        *gens.entry(id.clone()).or_default() += 1;
        if !all.contains(id) {
            all.push(id.clone());
            added.push(id.clone());
        }
    }
    store.kv_set(GEN, &serde_json::to_string(&gens)?)?;
    store.kv_set(OWED, &serde_json::to_string(&all)?)?;
    super::composio::publish_cached(store);
    Ok(added)
}

/// Ends the mark of `id` and puts its row back if the app is still there. Only after a fresh read of the holders was empty.
fn clear_owed(store: &Store, id: &str) -> Result<()> {
    let _guard = store.connector_lock.locked();
    let mut all = owed(store)?;
    all.retain(|o| o != id);
    store.kv_set(OWED, &serde_json::to_string(&all)?)?;
    super::composio::publish_cached(store);
    Ok(())
}

/// What the owner calls the app of `id`, for the words of an error (never the id).
fn app_name(store: &Store, id: &str) -> String {
    let toolkit = id.strip_prefix(super::composio::PREFIX).unwrap_or(id);
    super::composio::connections(store)
        .ok()
        .and_then(|all| all.into_iter().find(|c| c.toolkit == toolkit).map(|c| c.name))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| super::composio::title_case(toolkit))
}

/// Takes `connector` from every row that holds it. The first failure stops it and names the row.
async fn release_all(grants: &impl Grants, connector: &str, name: &str) -> Result<()> {
    let rows = grants.holders(connector).await.map_err(|e| anyhow!("couldn't see who uses {name}: {e:#}"))?;
    for row in rows {
        grants.release(&row, connector).await.map_err(|e| anyhow!("couldn't take {name} from {row}: {e:#}"))?;
    }
    Ok(())
}

/// Takes the app from every row, then reads the holders again: only an empty read ends its owed mark.
async fn settle(store: &Store, grants: &impl Grants, id: &str) -> Result<()> {
    let name = app_name(store, id);
    release_all(grants, id, &name).await?;
    let left = grants.holders(id).await.map_err(|e| anyhow!("couldn't see who uses {name}: {e:#}"))?;
    if !left.is_empty() {
        bail!("{name} is still held by {}", left.join(", "));
    }
    clear_owed(store, id)
}

/// Finishes every owed release (of `only` that app, or of all). Run by the host's start, a status poll and before a new
/// connection, so a release that failed once finishes by itself and a reconnect never meets an old grant. The first
/// failure is the error; the marks stay.
pub async fn settle_owed(store: &Store, grants: &impl Grants, only: Option<&str>) -> Result<()> {
    resolve_key_change(store, grants).await?;
    let mut first = None;
    for id in owed(store)? {
        if only.is_some_and(|t| id != format!("{}{t}", super::composio::PREFIX)) {
            continue;
        }
        if let Err(e) = settle(store, grants, &id).await {
            tracing::warn!(
                connector = id,
                error = format!("{e:#}"),
                "couldn't finish taking a removed app from its holders"
            );
            first.get_or_insert_with(|| anyhow!("Couldn't finish removing {}.", app_name(store, &id)));
        }
    }
    first.map_or(Ok(()), Err)
}

/// Removes the Composio app `composio-<toolkit>`. Not [`remove`]: kith-auth refuses to close a Composio id
/// (`connector_closable`) because the id is deliberately reused when the app is connected again, so there is no
/// tombstone and no close mark. What keeps an old grant from coming back on a reconnect is that none is left, and the
/// durable owed mark (`composio.release_owed`) until that is so. The order:
/// 0. read the holders (all rows, `agent@person` and retired agents' too): if kith-auth can't say, nothing has changed;
/// 1. mark the app owed, under the connector lock: its row and service file go, so nothing can connect it;
/// 2. delete its accounts at Composio. If Composio refuses before any went, the mark ends and nothing has changed;
///    if some went, the mark stays and the answer says so;
/// 3. take the app from every holder and read the holders again; an empty read ends the mark. A failure leaves the mark,
///    and the host finishes it by itself (start, status poll, or before the app is connected again).
pub async fn remove_composio(store: &Store, toolkit: &str, grants: &impl Grants) -> Result<()> {
    let id = format!("{}{toolkit}", super::composio::PREFIX);
    let name = app_name(store, &id);
    // Every failure's detail goes to host.log; the answer is the app's name and one plain sentence.
    let plain = |step: &str, e: &anyhow::Error, partly: bool| {
        tracing::warn!(connector = id, step, partly, error = format!("{e:#}"), "couldn't remove an app");
        anyhow!(
            "{}",
            if partly { format!("Couldn't finish removing {name}.") } else { format!("Couldn't remove {name}.") }
        )
    };
    grants.holders(&id).await.map_err(|e| plain("holders", &e, false))?;
    let ours = mark_owed(store, std::slice::from_ref(&id)).map_err(|e| plain("mark", &e, false))?;
    if let Err(failed) = super::composio::disconnect(store, toolkit).await {
        let why = failed.error;
        if failed.removed == 0 {
            // Only a mark this call set: an earlier release still owed keeps its mark and its holders.
            if !ours.is_empty() {
                clear_owed(store, &id)?;
            }
            return Err(plain("disconnect", &why, false));
        }
        return Err(plain("disconnect", &why, true));
    }
    settle(store, grants, &id).await.map_err(|e| plain("release", &e, true))
}

/// Before the key goes (`setComposioKey("")`): marks every Composio app owed (those the catalog, the cached accounts or an
/// earlier mark name) and takes each from every row that holds it. The marks stay until the caller has cleared the slot
/// and run [`settle_owed`], which reads the holders again. A failure stops it and the key stays.
pub async fn release_composio(store: &Store, grants: &impl Grants) -> Result<()> {
    let mut ids: Vec<String> = super::catalog::entries(store)?
        .into_iter()
        .filter(|e| e.kind == super::catalog::COMPOSIO)
        .map(|e| e.id)
        .collect();
    ids.extend(
        super::composio::connections(store)?.into_iter().map(|c| format!("{}{}", super::composio::PREFIX, c.toolkit)),
    );
    ids.extend(owed(store)?);
    ids.sort();
    ids.dedup();
    mark_owed(store, &ids)?;
    for id in ids {
        release_all(grants, &id, &app_name(store, &id)).await?;
    }
    Ok(())
}

/// The apps (toolkit slugs) of `before` that no account of `after` belongs to: a new Composio key (another project) that
/// does not list what the old one did.
pub fn gone_apps(before: &[super::composio::Connection], after: &[super::composio::Connection]) -> Vec<String> {
    let mut gone: Vec<String> = before
        .iter()
        .filter(|b| !before.iter().any(|x| x.toolkit == b.toolkit && after.iter().any(|a| a.id == x.id)))
        .map(|b| b.toolkit.clone())
        .collect();
    gone.sort();
    gone.dedup();
    gone
}

/// The host store's key of a Composio key change whose app lists were not compared yet: `{at, accounts}`, the accounts
/// the old key listed.
const KEY_CHANGE: &str = "composio.key_change";

#[derive(Serialize, Deserialize)]
struct KeyChange {
    at: i64,
    accounts: Vec<super::composio::Connection>,
}

/// Before a new key is set: keeps the accounts the old one lists, to compare with what the new one lists on the first good
/// read, even if that read fails now (an earlier note of an unfinished change is kept: it holds the oldest list).
pub fn note_key_change(store: &Store) -> Result<()> {
    if store.kv_read(KEY_CHANGE)?.is_some() {
        return Ok(());
    }
    let accounts = super::composio::connections(store)?;
    if accounts.is_empty() {
        return Ok(());
    }
    store.kv_set(KEY_CHANGE, &serde_json::to_string(&KeyChange { at: crate::store::now_ms(), accounts })?)
}

/// Releases the apps a changed key no longer lists, once a read with the new key has been saved (`refreshed_at` after
/// the note). Without a key the note is dropped: clearing the key releases everything itself.
async fn resolve_key_change(store: &Store, grants: &impl Grants) -> Result<()> {
    let Some(raw) = store.kv_read(KEY_CHANGE)? else { return Ok(()) };
    let note: KeyChange = serde_json::from_str(&raw).context("the note of a Composio key change can't be read")?;
    match super::composio::cached(store)? {
        None => store.kv_delete(KEY_CHANGE),
        Some((after, read_at)) if read_at > note.at => {
            release_apps(store, grants, &gone_apps(&note.accounts, &after)).await?;
            store.kv_delete(KEY_CHANGE)
        }
        Some(_) => Ok(()),
    }
}

/// Takes the apps `toolkits` from every holder: marked first, then released, then the mark ends once the holders read empty.
pub async fn release_apps(store: &Store, grants: &impl Grants, toolkits: &[String]) -> Result<()> {
    let ids: Vec<String> = toolkits.iter().map(|t| format!("{}{t}", super::composio::PREFIX)).collect();
    mark_owed(store, &ids)?;
    for id in &ids {
        settle(store, grants, id).await?;
    }
    Ok(())
}

/// Steps 1 to 3, each only when the one before it went through. The error says whether a step already ran (`true`: the
/// close went through, so removing again finishes it) next to the step's own words, which are for the log.
async fn take_accounts(accounts: &impl Accounts, id: &str) -> Result<(), (bool, anyhow::Error)> {
    accounts.close(id).await.map_err(|e| (false, e.context("the core couldn't close it")))?;
    accounts.purge(id).await.map_err(|e| (true, e.context("its keys couldn't be deleted")))?;
    accounts.drop_accounts(id).await.map_err(|e| (true, e.context("its accounts couldn't be dropped")))
}

#[cfg(test)]
#[allow(clippy::unused_async_trait_impl)] // the fake grants have nothing to wait for
mod tests {
    use super::super::{Connector, add_connector, connector_id, save_connectors};
    use super::*;
    use anyhow::bail;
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
            migrated_inc: None,
            optional_keys: std::collections::BTreeSet::new(),
            track: crate::market::Track::default(),
        }
    }

    /// kith-auth's three steps as the core and the Keychain keep their effect: `calls` is what was asked, in order, as
    /// `step connector`. `closed` is the core's mark (never reopened); `fail` makes one step fail until `heal` is called,
    /// as a core that is down or a Keychain that won't let go would. A connect after the close is refused here as the core
    /// refuses it (`connect`).
    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<String>>,
        closed: Mutex<Vec<String>>,
        held: Mutex<Vec<(String, String)>>,
        fail: Mutex<Option<&'static str>>,
    }

    impl Fake {
        fn holding(rows: &[(&str, &str)]) -> Self {
            Self { held: Mutex::new(rows.iter().map(|(a, c)| ((*a).into(), (*c).into())).collect()), ..Self::default() }
        }
        fn of(&self, id: &str) -> Vec<String> {
            self.held.lock().unwrap().iter().filter(|(_, c)| c == id).map(|(a, _)| a.clone()).collect()
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
        fn failing(step: &'static str) -> Self {
            Self { fail: Mutex::new(Some(step)), ..Self::default() }
        }
        fn heal(&self) {
            *self.fail.lock().unwrap() = None;
        }
        fn record(&self, step: &'static str, connector: &str) -> Result<()> {
            self.calls.lock().unwrap().push(format!("{step} {connector}"));
            if *self.fail.lock().unwrap() == Some(step) {
                bail!("the {step} step failed");
            }
            Ok(())
        }
        /// A connect of `agent`: refused once the connector is closed, as `secretGrant` is (core: the `secret_accounts` tests).
        fn connect(&self, agent: &str, connector: &str) -> Result<()> {
            if self.closed.lock().unwrap().iter().any(|c| c == connector) {
                bail!("{connector} is being removed");
            }
            self.held.lock().unwrap().push((agent.into(), connector.into()));
            Ok(())
        }
    }

    impl Accounts for Fake {
        async fn close(&self, connector: &str) -> Result<()> {
            self.record("close", connector)?;
            let mut closed = self.closed.lock().unwrap();
            if !closed.iter().any(|c| c == connector) {
                closed.push(connector.into());
            }
            self.held.lock().unwrap().retain(|(_, c)| c != connector);
            Ok(())
        }
        async fn purge(&self, connector: &str) -> Result<()> {
            self.record("purge", connector)
        }
        async fn drop_accounts(&self, connector: &str) -> Result<()> {
            self.record("drop", connector)
        }
    }

    fn install(store: &Store, name: &str) -> String {
        add_connector(store, connector("", name)).expect("add")["id"].as_str().expect("id").to_owned()
    }

    #[tokio::test]
    async fn removing_a_connector_closes_before_it_deletes_anything() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::holding(&[("nova", &id), ("house@sam", &id), ("ghost", "other")]);
        remove(&store, &id, &grants).await.expect("removed");
        assert_eq!(
            grants.calls(),
            [format!("close {id}"), format!("purge {id}"), format!("drop {id}")],
            "close, then purge, then drop"
        );
        assert!(grants.of(&id).is_empty(), "no grant is left, retired agents' and agent@person rows included");
        assert_eq!(grants.of("other"), ["ghost"], "another connector's grants stay");
        assert_eq!(connectors(&store).unwrap().len(), 0);
        assert_eq!(removed_ids(&store).unwrap(), [id]);
    }

    #[tokio::test]
    async fn a_connector_with_no_accounts_removes_cleanly() {
        let store = store();
        let id = install(&store, "Notion");
        remove(&store, &id, &Fake::default()).await.expect("removed");
        assert_eq!(connectors(&store).unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_connect_after_the_close_is_refused_and_stays_refused() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::holding(&[("nova", &id)]);
        *grants.fail.lock().unwrap() = Some("purge");
        remove(&store, &id, &grants).await.expect_err("stopped after the close");
        assert!(grants.connect("sam", &id).is_err(), "the connector is closed: a late connect is refused");
        grants.heal();
        remove(&store, &id, &grants).await.expect("finished");
        assert!(grants.connect("sam", &id).is_err(), "the mark is never reopened for a removed id");
        assert!(grants.of(&id).is_empty(), "no grant is left");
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
        // And a connect of the old id is refused, so it can't follow the reinstall.
        assert!(grants.connect("nova", &id).is_err());
        assert_eq!(grants.of(&again), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_remove_that_stopped_at_any_step_finishes_when_run_again() {
        for step in ["close", "purge", "drop"] {
            let store = store();
            let id = install(&store, "Notion");
            let grants = Fake { held: Mutex::new(vec![("nova".into(), id.clone())]), ..Fake::failing(step) };
            let e = remove(&store, &id, &grants).await.expect_err("refused");
            // The step's own words go to the log; the answer says whether removing again finishes it.
            let said = if step == "close" { "Couldn't remove Notion." } else { "Couldn't finish removing Notion." };
            assert_eq!(format!("{e:#}"), said, "{step}");
            assert_eq!(connectors(&store).unwrap().len(), 1, "the row stays when {step} failed");
            assert!(removed_ids(&store).unwrap().is_empty(), "no tombstone when {step} failed");
            let after: Vec<String> = ["close", "purge", "drop"]
                .iter()
                .take_while(|s| **s != step)
                .chain([&step])
                .map(|s| format!("{s} {id}"))
                .collect();
            assert_eq!(grants.calls(), after, "no step ran after the one that failed ({step})");
            grants.heal();
            remove(&store, &id, &grants).await.expect("finished");
            assert_eq!(connectors(&store).unwrap().len(), 0, "removed after a failed {step}");
            assert_eq!(removed_ids(&store).unwrap(), std::slice::from_ref(&id));
            assert!(grants.of(&id).is_empty(), "no grant is left");
            remove(&store, &id, &grants).await.expect("a third remove is no error");
        }
    }

    #[tokio::test]
    async fn a_core_that_is_down_refuses_the_remove_and_deletes_nothing() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::failing("close");
        let e = remove(&store, &id, &grants).await.expect_err("refused");
        assert_eq!(format!("{e:#}"), "Couldn't remove Notion.", "the display name, one plain sentence");
        assert_plain(&format!("{e:#}"));
        assert_eq!(grants.calls(), [format!("close {id}")], "nothing was purged or dropped");
        assert_eq!(connectors(&store).unwrap().len(), 1);
        assert!(removed_ids(&store).unwrap().is_empty(), "no tombstone");
    }

    /// No program, crate, step or method list: the answer is for a person.
    fn assert_plain(said: &str) {
        for word in ["kith-auth", "core-call", "authority", "is not one of", "notion"] {
            assert!(!said.contains(word), "{word} in {said}");
        }
    }

    #[tokio::test]
    async fn a_failure_after_the_close_says_removing_again_finishes_it() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::failing("purge");
        let e = remove(&store, &id, &grants).await.expect_err("partly");
        assert_eq!(format!("{e:#}"), "Couldn't finish removing Notion.");
        assert_plain(&format!("{e:#}"));
    }

    #[tokio::test]
    async fn a_second_remove_is_not_an_error() {
        let store = store();
        let id = install(&store, "Notion");
        let grants = Fake::holding(&[("nova", &id)]);
        remove(&store, &id, &grants).await.expect("removed");
        remove(&store, &id, &grants).await.expect("not installed, no error");
        remove(&store, "never-was", &Fake::failing("close")).await.expect("unknown id");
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
