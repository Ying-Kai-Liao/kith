//! A connect card's settle: the owner has connected the app (or the connector was ready all along), so the asking agent is
//! given it and the card is saved. Every trigger runs this one function: `connectCheck`, a finished native sign-in, the card
//! sweep, and the host's start for a claim a restart cut short.
//!
//! The order is the model's (verification/connect-settle, ConnectSettle.tla), and a Composio app can be disconnected at any
//! moment (`market/removal.rs`), which reuses its id and leaves no tombstone, so a grant that lands after the release has
//! looked at the holders would reach the next account of the app and nobody would take it back:
//!
//! 1. `removal::mark_owed` raises the app's generation in the same locked step as its mark;
//! 2. under the connector lock, while the app is not owed: claim the card and keep `g0`, the generation, on its row;
//! 3. read the pending account (network, no lock);
//! 4. under the lock, while not owed and the generation is still `g0`: mark the row `granting` (durable);
//! 5. grant (`kith <agent> connect`, a subprocess, no lock);
//! 6. under the lock: owed, or the generation moved: take the grant back and void the card; otherwise save it, then offer the
//!    agent its resume;
//! 7. a row marked `granting` ends only saved or voided, never released: also when the grant was refused, and at the host's
//!    start, where `g0` is read from the row again;
//! 8. Not now and the clock skip such a row;
//! 9. at completion the same agent's other open `signin` cards for the app are settled, each under its own claim. Another
//!    agent's open `signin` card is its own consent: it turns into a `grant` card naming the new account and waits for its
//!    own tap.
//!
//! Every closer that is not this module skips a row marked `granting` (`card_withdraw`, the person and rename withdraws, the
//! clock), and this module closes one only through `connect_save` and `connect_void`, which clear the marks in the same
//! transaction. A grant that keeps failing for a reason other than a removal is voided once the card's own deadline has
//! passed. A marked row whose card is closed and not saved is taken back and cleared ([`recover_orphan`]).
//!
//! The connector lock is a `std` mutex: nothing is awaited under it. A native connector's id is tombstoned when it is removed
//! and the core refuses a late connect (AccountGrants.tla), so for it only the claim, the `granting` mark and the sweep
//! apply: it has no generation and is "owed" only if it is gone from the catalog.

use super::ports::{Ports, Via};
use super::{CLAIM_MS, RESUME_KEEP_MS, entry_end};
use crate::LockExt;
use crate::cards::{Card, follow_up, secret::Slot};
use crate::hub::Hub;
use crate::market::{catalog, removal};
use crate::store::{ConnectRow, Store, now_ms};
use std::sync::Arc;

#[derive(Debug, PartialEq, Eq)]
pub enum Settled {
    /// The agent was given the app and the card is saved.
    Saved,
    /// A removal came between: nothing is left granted and the card is closed.
    Voided,
    /// Not usable yet (still signing in, or the app is being removed): the card stays open.
    NotYet,
    /// The card is closed or is none of ours.
    Closed,
    /// Another answer of this card is in flight.
    Busy,
    /// The row is marked `granting` and a step failed: the next sweep finishes it.
    Retry,
}

/// Whether the app is being removed (or its state can't be read: unknown reads as owed, nothing is given on a guess).
fn owed(store: &Store, row: &ConnectRow) -> bool {
    if row.kind == "composio" {
        return removal::owed(store).map_or(true, |all| all.contains(&row.service));
    }
    catalog::entries(store).map_or(true, |all| !all.iter().any(|e| e.id == row.service))
}

/// The app's removal generation; None when it can't be read. A native connector has none.
fn generation(store: &Store, row: &ConnectRow) -> Option<i64> {
    if row.kind == "composio" { removal::generation(store, &row.service).ok() } else { Some(0) }
}

fn release(store: &Store, card_id: &str) {
    if let Err(error) = store.connect_release(card_id) {
        tracing::warn!(card = card_id, error = format!("{error:#}"), "couldn't release a connect card's claim");
    }
}

/// Settles one card, then the same agent's other open `signin` cards of the app (rule 9); another agent's become `grant`
/// cards for their own tap.
pub async fn settle(hub: &Arc<Hub>, ports: &impl Ports, card_id: &str, via: Via) -> Settled {
    let done = hub.store.connect_row(card_id);
    let result = settle_one(hub, ports, card_id, via).await;
    if result == Settled::Saved
        && let Some(done) = done
    {
        let agent = hub.store.card(&done.card_id).map(|c| c.agent);
        for row in hub.store.connect_rows_open(Some(&done.service)) {
            if row.plan != "signin" || row.card_id == done.card_id {
                continue;
            }
            let Some(other) = hub.store.card(&row.card_id) else { continue };
            if Some(&other.agent) != agent.as_ref() {
                super::flip_to_grant(hub, &other, &row);
                continue;
            }
            // Composio: the account that finished is the one this card waits for too.
            if done.kind == "composio" {
                let Some(pending) = &done.pending else { continue };
                if let Err(error) = hub.store.connect_set_pending(&row.card_id, pending, None) {
                    tracing::warn!(
                        card = row.card_id,
                        error = format!("{error:#}"),
                        "couldn't point a connect card at an account"
                    );
                    continue;
                }
            }
            settle_one(hub, ports, &row.card_id, Via::Direct).await;
        }
    }
    result
}

async fn settle_one(hub: &Arc<Hub>, ports: &impl Ports, card_id: &str, via: Via) -> Settled {
    let store = &hub.store;
    let Some(card) = store.card(card_id).filter(|c| c.state.open()) else { return Settled::Closed };
    let Some(row) = store.connect_row(card_id) else { return Settled::Closed };
    let Some(_slot) = Slot::take(card_id) else { return Settled::Busy };
    if row.granting {
        // An earlier settle stopped after its mark: it ends saved or voided, never released.
        return resume_granting(hub, ports, &card, &row).await;
    }
    // 2: the claim, and g0 on it, while the app is not owed.
    let now = now_ms();
    let claimed = {
        let _lock = store.connector_lock.locked();
        match generation(store, &row) {
            Some(g0) if !owed(store, &row) => {
                store.connect_claim(card_id, now, now + CLAIM_MS, g0).map(|c| c.map(|_| g0))
            }
            _ => return Settled::NotYet,
        }
    };
    let g0 = match claimed {
        Ok(Some(g0)) => g0,
        Ok(None) => return Settled::Closed,
        Err(error) => {
            tracing::warn!(card = card_id, error = format!("{error:#}"), "couldn't claim a connect card");
            return Settled::NotYet;
        }
    };
    // 3: the pending account.
    if !ports.ready(store, &row, via).await.unwrap_or(false) {
        release(store, card_id);
        return Settled::NotYet;
    }
    // 4: still not owed and the same generation: from here the claim ends saved or voided.
    let marked = {
        let _lock = store.connector_lock.locked();
        !owed(store, &row) && generation(store, &row) == Some(g0) && store.connect_granting(card_id).unwrap_or(false)
    };
    if !marked {
        release(store, card_id);
        return Settled::NotYet;
    }
    // 5: the grant. A refusal is judged below with everything else.
    let granted = ports.grant(&card.agent, &row.service).await;
    if let Err(error) = &granted {
        tracing::warn!(card = card_id, error = format!("{error:#}"), "couldn't give an agent a connector");
    }
    finish(hub, ports, &card, &row, g0, granted.is_ok()).await
}

/// A claim marked `granting` that no settle is running (a restart, a step that failed): from its row's own `g0`, take the
/// grant back and void the card if a removal came since, else grant again (idempotent) and save.
pub(super) async fn resume_granting(hub: &Arc<Hub>, ports: &impl Ports, card: &Card, row: &ConnectRow) -> Settled {
    let store = &hub.store;
    let Some(g0) = row.g0 else {
        // Marked but with no generation: it can't be shown that no removal came, so nothing stays granted.
        return finish(hub, ports, card, row, -1, false).await;
    };
    let bad = {
        let _lock = store.connector_lock.locked();
        owed(store, row) || generation(store, row) != Some(g0)
    };
    let granted = !bad && ports.grant(&card.agent, &row.service).await.is_ok();
    finish(hub, ports, card, row, g0, granted).await
}

enum Verdict {
    Save(Box<Card>),
    Void,
    Wait,
}

/// 6: decides under the lock, with the save in the same step.
async fn finish(hub: &Arc<Hub>, ports: &impl Ports, card: &Card, row: &ConnectRow, g0: i64, granted: bool) -> Settled {
    let store = &hub.store;
    let verdict = {
        let _lock = store.connector_lock.locked();
        if owed(store, row) || generation(store, row) != Some(g0) {
            Verdict::Void
        } else if granted {
            let now = now_ms();
            match store.connect_save(&card.id, "owner", now, now + RESUME_KEEP_MS) {
                Ok(Some(saved)) => Verdict::Save(Box::new(saved)),
                other => {
                    // Every other closer skips a marked row, so this is a store failure after the grant: the row stays
                    // marked and the next sweep tries again.
                    tracing::error!(card = %card.id, ok = other.is_ok(), "an agent was given a connector but its card couldn't be saved");
                    Verdict::Wait
                }
            }
        } else if row.claim_deadline.is_some_and(|d| now_ms() > d) {
            // The grant keeps failing for a reason that is no removal and the card's own time is up: nothing stays granted.
            Verdict::Void
        } else {
            Verdict::Wait
        }
    };
    match verdict {
        Verdict::Save(saved) => {
            entry_end(hub, &saved, "answered", "connected", Some("connect"));
            follow_up(hub, &saved);
            Settled::Saved
        }
        Verdict::Wait => Settled::Retry,
        Verdict::Void => {
            // The take-back is idempotent and runs outside the lock; the row stays `granting` until it has worked, so a
            // restart in between takes it back again.
            if let Err(error) = ports.take_back(&card.agent, &row.service).await {
                tracing::warn!(card = %card.id, error = format!("{error:#}"), "couldn't take a connector back from an agent");
                return Settled::Retry;
            }
            if let Err(error) = store.connect_void(&card.id) {
                tracing::warn!(card = %card.id, error = format!("{error:#}"), "couldn't void a connect card");
                return Settled::Retry;
            }
            entry_end(hub, card, "cancelled", "voided", None);
            Settled::Voided
        }
    }
}

/// A card nobody settles holds its claim only until the next look: the host's start, and every sweep, finish what a stopped
/// settle left (`granting`: saved or voided; a claim that gave nothing: released).
pub(super) async fn recover(hub: &Arc<Hub>, ports: &impl Ports, row: ConnectRow, _slot: Slot) {
    let Some(card) = hub.store.card(&row.card_id).filter(|c| c.state.open()) else {
        recover_orphan(hub, ports, &row).await;
        return;
    };
    if row.granting {
        resume_granting(hub, ports, &card, &row).await;
    } else {
        release(&hub.store, &row.card_id);
    }
}

/// A row marked `granting` whose card was closed some other way and not saved: the grant may stand with nothing behind it,
/// so it is taken back (retried by the next sweep until it works) and only then are the marks cleared.
pub(super) async fn recover_orphan(hub: &Arc<Hub>, ports: &impl Ports, row: &ConnectRow) {
    let Some(card) = hub.store.card(&row.card_id) else {
        let _ = hub.store.connect_done(&row.card_id);
        return;
    };
    if !row.granting {
        let _ = hub.store.connect_done(&row.card_id);
        return;
    }
    if let Err(error) = ports.take_back(&card.agent, &row.service).await {
        tracing::warn!(card = %card.id, error = format!("{error:#}"), "couldn't take a connector back from an agent");
        return;
    }
    let _ = hub.store.connect_done(&row.card_id);
}
