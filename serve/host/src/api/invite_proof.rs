//! `proveInvite`: how an invited person's new device becomes a member's (guest onboarding D2-lite).
//!
//! A device that the cloud says belongs to an invited account is approved here without the owner (`remote::cloud`), but
//! stays *unproven*: it may call only this method. It becomes a member's when it shows **the invite's token** (`token`):
//! the link, which the cloud never saw (it only knows sha256 of sha256 of it). The check and the write are one step
//! ([`crate::store::Store::seat_device`]), so a revoke is before it or after it, never between.
//!
//! The first account that proves an unbound invite's token is seated at once and the owner is told "joined" afterwards,
//! not asked first (Kai, 2026-12-06). A bound invite (package D) will add its own check at [`bound_to_other`].
//!
//! A person who is set aside (revoked) proves nothing, under any id the host may hold them under.

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::people::hex;
use super::str_arg;
use crate::chat::invite_rooms;
use crate::hub::Hub;
use crate::remote::{core_revokes, crypto};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Wrong tries a device may make at `proveInvite` per window.
const PROOF_TRIES: usize = 5;
const PROOF_WINDOW: std::time::Duration = std::time::Duration::from_secs(10 * 60);
static PROOF_ATTEMPTS: std::sync::Mutex<BTreeMap<String, Vec<std::time::Instant>>> =
    std::sync::Mutex::new(BTreeMap::new());

/// The tries are per device key in this process; each test starts with none.
#[cfg(test)]
pub(super) fn forget_attempts() {
    PROOF_ATTEMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
}

fn refused(why: &str) -> anyhow::Error {
    NotAllowed(why.to_owned()).into()
}

/// Whether the person is set aside under any id the host may hold them under (a rename keeps the old id held). A host
/// that can't read the ids says yes: nothing is proved on a guess.
async fn suspended_any(hub: &Hub, person: &str) -> bool {
    match core_revokes::held(person).await {
        Ok(h) => h.ids.iter().any(|id| hub.store.is_suspended(id)),
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), person, "couldn't read a person's ids to prove an invite");
            true
        }
    }
}

/// Hook for bound invites (package D, C1): an invite made for one account refuses another account's device. Invites are
/// unbound today, so the first account that proves the token is seated.
fn bound_to_other(_invite: &str, _user: &str) -> bool {
    false
}

/// `proveInvite {inviteId, token}` -> `{proven}`.
pub(super) async fn prove_invite(hub: &Arc<Hub>, caller: &Caller, b: &Value) -> Result<Value> {
    let Principal::Unproven(person) = principal(&hub.store, caller) else {
        bail!("This device has already shown its invite.");
    };
    let key = caller.device_key().to_owned();
    {
        let mut tries = PROOF_ATTEMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mine = tries.entry(key.clone()).or_default();
        mine.retain(|t| t.elapsed() < PROOF_WINDOW);
        if mine.len() >= PROOF_TRIES {
            return Err(refused("Too many tries. Wait a few minutes."));
        }
        mine.push(std::time::Instant::now());
    }
    let (id, token) = (str_arg(b, "inviteId")?, str_arg(b, "token")?);
    // F2: a revoked person proves nothing.
    if suspended_any(hub, &person).await {
        return Err(refused("This person's access is paused."));
    }
    let membership = hub.store.memberships()?.into_iter().find(|m| m.person_id == person && m.invite_id == id);
    let stored = hub.store.invite(id).filter(|i| i.person_id == person);
    let (Some(membership), Some(stored)) = (membership, stored) else {
        return Err(refused("That isn't this invite's token."));
    };
    let given = crypto::sha256(&[hex(&crypto::sha256(&[token.as_bytes()])).as_bytes()]);
    if !crypto::ct_eq(&crypto::sha256(&[stored.token_hash.as_bytes()]), &given) {
        return Err(refused("That isn't this invite's token."));
    }
    if bound_to_other(id, &membership.user_id) {
        return Err(refused("This invite is for another account."));
    }
    // The re-check and the write are one transaction: a revoke is before it (it finds nothing) or after it.
    if !hub.store.seat_device(&key, &person, id, &membership.user_id)? {
        return Err(refused("This device can't be let in any more."));
    }
    PROOF_ATTEMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
    // The rooms the invite names: a failure there is logged and retried at the next prove or start, never the prove's.
    invite_rooms::reconcile(hub.clone()).await;
    Ok(json!({"proven": true}))
}
