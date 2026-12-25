//! Which Claude accounts a background run (tidying, thread summaries, catch-up) may use, and which of them it takes.
//! It is Claude whatever the agent's turns run on, so it also uses the shared set's Claude accounts when cross-harness
//! is off: that switch only says whether the agent's own turns may change engine. In order of precedence:
//!
//! 1. a pin with `only`: the pin alone;
//! 2. the agent's own `accounts` list: the Claude accounts in its order, none (an empty list too) being none;
//! 3. else the Claude accounts in the agent's order, then the shared set's others in set order;
//! 4. with no shared set, the default `claude` login counts;
//! 5. a settings file that can't be used adds nothing: only the Claude accounts of the chain.

use crate::agent::backups::{ChainEntry, KernelAccounts, NoAccount, OutText};
use crate::hub::Hub;
use anyhow::Result;
use kith_kernel::accounts::{self, Ctx, System, settings};
use kith_kernel::paths::Paths;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// `kith account list` asks each login's status.
const LIST_TIMEOUT: Duration = Duration::from_secs(30);

/// The settings the rules read, and the harness the agent runs on.
struct Configured {
    set: serde_json::Map<String, Value>,
    harness: String,
}

/// None: the file is there and can't be read or parsed, so it may hold a pin nobody can see. Blocking.
fn read(folders: &Paths, kernel: PathBuf, agent: &str) -> Option<Configured> {
    let file = folders.machine.join("settings.json");
    if std::fs::read_to_string(file).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
        return None;
    }
    settings::read_valid(&folders.machine)?;
    let system = System { kernel: kernel.clone() };
    let ctx = Ctx {
        machine: folders.machine.clone(),
        agents: folders.agents.clone(),
        kernel,
        home: folders.home.clone(),
        claude_config_dir: None,
        out: &system,
    };
    // Read again, in the account-set shape whatever the file's age.
    let set = settings::read(&ctx);
    let harness = accounts::agent_harness(accounts::agent_md_of(&ctx, agent).as_deref());
    Some(Configured { set, harness })
}

fn is_claude(id: &str) -> bool {
    matches!(accounts::split(id).0.split(':').next(), Some("claude" | "claude-api"))
}

struct Allowed {
    /// In the order they are tried.
    ids: Vec<String>,
    /// Nothing is configured, so `claude` is the default login: it runs whatever its status reads, and its own refusal
    /// names the fix.
    default_login: bool,
}

/// The rules of the module. `chain` is the agent's chain as last read; when it has not been read yet the order comes
/// from the settings.
fn allowed(configured: Option<&Configured>, agent: &str, chain: &[ChainEntry]) -> Allowed {
    let mut order: Vec<String> = chain.iter().map(|e| e.id.clone()).collect();
    let Some(Configured { set, harness }) = configured else {
        order.retain(|id| is_claude(id));
        return Allowed { ids: order, default_login: false };
    };
    if order.is_empty() {
        order = accounts::static_order(set, agent, harness).0;
    }
    let pin = settings::pin(set, agent);
    if let Some(pin) = pin.as_ref().filter(|p| p.only) {
        let ids = Some(pin.id.clone()).filter(|id| is_claude(id)).into_iter().collect();
        return Allowed { ids, default_login: false };
    }
    let (ids, wher) = settings::accounts(set, agent);
    let own = ids.clone().filter(|_| wher == "agent");
    order.retain(|id| is_claude(id));
    if let Some(own) = own {
        order.retain(|id| own.contains(id) || pin.as_ref().is_some_and(|p| p.id == *id));
        return Allowed { ids: order, default_login: false };
    }
    // Without an own list, `accounts` gave the shared set.
    let default_login = ids.is_none();
    for id in ids.into_iter().flatten().filter(|id| is_claude(id)) {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    if default_login && order.is_empty() {
        order.push("claude".to_owned());
    }
    Allowed { ids: order, default_login }
}

/// The accounts of `ids` that the chain has no row for, as `kith account list` reads them now (their out marks go to
/// the host's). Read once in a while, as the chain is. A kith that can't say gives none, and the launch is left to say.
async fn rows_outside_chain(hub: &Arc<Hub>, bin: &Path, agent: &str, ids: &[String]) -> Vec<ChainEntry> {
    if let Some(known) = hub.backups.known_extras(agent, ids) {
        return known;
    }
    let generation = hub.backups.generation();
    let args = ["account", "list", "--agent", agent, "--json"];
    let read = crate::agent::hq::run(bin, &args, None, LIST_TIMEOUT)
        .await
        .and_then(|out| Ok(serde_json::from_str::<Value>(out.trim())?));
    let rows = match read {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(agent, error = format!("{error:#}"), "couldn't list accounts for a background run");
            return Vec::new();
        }
    };
    let doc = json!({"order": ids, "accounts": rows, "main": ""});
    let Some(view) = KernelAccounts::parse(&doc, hub.backups.now()) else { return Vec::new() };
    hub.backups.set_extras(agent, &view, generation);
    view.chain
}

/// The account a background run launches on by name, or None for the plain launch. `held`: the host holds keys for the
/// default Claude login.
pub(crate) async fn pick(
    hub: &Arc<Hub>,
    bin: &Path,
    folders: Paths,
    agent: &str,
    chain: &[ChainEntry],
    held: bool,
) -> Result<Option<String>> {
    let kernel = crate::kernel::current_kernel().unwrap_or_else(|| folders.home.join("kith/kernel"));
    let name = agent.to_owned();
    let configured = tokio::task::spawn_blocking(move || read(&folders, kernel, &name)).await?;
    let allowed = allowed(configured.as_ref(), agent, chain);
    if allowed.ids.is_empty() {
        // With a chain not read yet and nothing to say what it holds, the plain launch is checked once made.
        if chain.is_empty() && configured.is_none() {
            return Err(NoAccount(OutText::cant_run(
                "Background work runs only on Claude, and this Mac's account settings can't be read. Fix \\
                 settings.json."
                    .to_owned(),
            ))
            .into());
        }
        return Err(NoAccount(OutText::cant_run(format!(
            "This agent has no Claude account, and its background work (tidying, thread summaries, catch-up) runs \\
             only on Claude. Add one to its accounts (`kith account set ID... --agent {agent}`, naming the ones it has \\
             too), or unpin it if it is pinned to another account."
        )))
        .into());
    }
    let outside: Vec<String> = allowed.ids.iter().filter(|id| !chain.iter().any(|e| e.id == **id)).cloned().collect();
    let rows = if outside.is_empty() { Vec::new() } else { rows_outside_chain(hub, bin, agent, &outside).await };
    let candidates: Vec<ChainEntry> = allowed
        .ids
        .iter()
        .map(|id| {
            let row = chain.iter().chain(&rows).find(|e| e.id == *id).cloned();
            let mut entry = row.unwrap_or_else(|| ChainEntry::unread(id));
            entry.ready |= allowed.default_login && id == "claude";
            entry
        })
        .collect();
    hub.backups.pick_claude(agent, chain, &candidates, held).map_err(|e| NoAccount(e).into())
}
