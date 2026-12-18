//! What a connect card's settle does outside the host's own state: reads the account a sign-in started, asks who holds the
//! app, and gives or takes back the grant. A trait so the settle's order (settle.rs, verification/connect-settle) can be
//! tried against a stand-in that lands a removal at any step; [`Live`] is the real one.

use crate::market::{catalog, composio, removal};
use crate::store::{ConnectRow, Store};
use anyhow::{Result, anyhow};

/// How fresh a read of the owner's Composio accounts has to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// Ask Composio about the pending account now (a tap, a finished sign-in).
    Direct,
    /// The cached list when it is under a minute old (the card sweep): one read serves every open card.
    Cached,
}

pub trait Ports {
    /// Whether what the card waits for is usable: its pending account is active (or, for a card with none, the app already
    /// is, which only a `grant` card counts), or the native connector is signed in. Reads only the owner's Composio user,
    /// never a guest's own account, and holds no lock.
    async fn ready(&self, store: &Store, row: &ConnectRow, via: Via) -> Result<bool>;
    /// Every row that holds the connector (agents, `agent@person` rows, retired agents').
    async fn holders(&self, connector: &str) -> Result<Vec<String>>;
    /// `kith <agent> connect <connector>`. Idempotent: an agent that holds it is not an error.
    async fn grant(&self, agent: &str, connector: &str) -> Result<()>;
    /// Takes the connector from `agent` (`kith-auth disconnect`). A row that holds nothing is not an error.
    async fn take_back(&self, agent: &str, connector: &str) -> Result<()>;
}

/// The real ports: Composio, the connector catalog, kith-auth and the `kith` command.
pub struct Live;

fn toolkit_of(service: &str) -> &str {
    service.strip_prefix(composio::PREFIX).unwrap_or(service)
}

impl Ports for Live {
    async fn ready(&self, store: &Store, row: &ConnectRow, via: Via) -> Result<bool> {
        if row.kind != "composio" {
            let all = catalog::entries(store)?;
            let entry = all.iter().find(|e| e.id == row.service).ok_or_else(|| anyhow!("unknown connector"))?;
            return Ok(entry.auth != "signedOut");
        }
        let toolkit = toolkit_of(&row.service);
        match (&row.pending, via) {
            (Some(id), Via::Direct) => {
                let v = composio::connection(store, id).await?;
                Ok(v["status"] == "active" && v["toolkit"].as_str().is_none_or(|t| t == toolkit))
            }
            (Some(id), Via::Cached) => {
                let all = composio::refresh_if_stale(store).await?;
                Ok(all.iter().any(|c| c.id == *id && c.active() && c.toolkit == toolkit))
            }
            // No sign-in of this card's own: only a card that offers an account that is already there counts it.
            (None, _) if row.plan == "grant" => {
                let all = composio::refresh_if_stale(store).await?;
                Ok(composio::preferred(&all, toolkit).is_some_and(composio::Connection::active))
            }
            (None, _) => Ok(false),
        }
    }

    async fn holders(&self, connector: &str) -> Result<Vec<String>> {
        use removal::Grants as _;
        removal::AuthCli.holders(connector).await
    }

    async fn grant(&self, agent: &str, connector: &str) -> Result<()> {
        crate::api::kith_tools::connect(agent, connector).await.map(drop)
    }

    async fn take_back(&self, agent: &str, connector: &str) -> Result<()> {
        use removal::Grants as _;
        removal::AuthCli.release(agent, connector).await
    }
}
