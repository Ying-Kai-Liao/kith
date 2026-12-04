//! `proveInvite`: how an invited person's new device becomes a member's (guest onboarding D2, model/InviteWait.tla).
//!
//! A device that the cloud says belongs to an invited account is approved here without the owner (`remote::cloud`), but
//! stays *unproven*: it may call only this method. It becomes a member when one of these holds, each re-checked in the
//! same step as the write ([`crate::store::Store::seat_device`]):
//!
//! - **the invite's token** (`token`): the link, which the cloud never saw (it only knows sha256 of sha256 of it);
//! - **an address proof** (`idToken`): a Clerk JWT of the template `kith-host-proof`, verified here ([`super::proof_jwt`]),
//!   whose `sub` is the account that joined this invite, whose `email` is verified and is the address the invite was made
//!   for, and only while [`proof_jwt::MATCHED_PROOF`] allows it;
//! - **the owner's yes** to the card ("Ben used your invite", `cards::invite_wait`) when a signed-in device is not that.
//!
//! A person who is set aside (revoked) proves nothing, under any id the host may hold them under.

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::people::hex;
use super::{invite_address, proof_jwt, str_arg};
use crate::cards::invite_wait;
use crate::chat::invite_rooms;
use crate::hub::Hub;
use crate::remote::{core_revokes, crypto};
use crate::store::{Wait, now_ms};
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

/// Whether an address proof may seat a device by itself. The constant is the answer to the open Clerk question (see
/// [`proof_jwt::MATCHED_PROOF`]); a test turns it on for the host it builds.
fn matched_allowed(hub: &Hub) -> bool {
    #[cfg(test)]
    if hub.store.kv_get("test_matched_proof").is_some() {
        return true;
    }
    let _ = hub;
    proof_jwt::MATCHED_PROOF
}

/// Whether the person is set aside under any id the host may hold them under. A host that can't read the ids says yes:
/// nothing is proved on a guess.
async fn suspended_any(hub: &Hub, person: &str) -> bool {
    match core_revokes::held(person).await {
        Ok(h) => h.ids.iter().any(|id| hub.store.is_suspended(id)),
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), person, "couldn't read a person's ids to prove an invite");
            true
        }
    }
}

/// The address kind and value the invite was made for, when it is an email: a phone never proves anything by itself (a
/// text can be forwarded or recycled to another person).
fn email_of(hub: &Hub, invite: &str) -> Option<String> {
    let (kind, address) = hub.store.invite_address(invite)?;
    (kind == invite_address::Kind::Email.as_str()).then_some(address)
}

/// `proveInvite {inviteId, token?, idToken?}` -> `{proven}`, or `{proven: false, waiting: true}` while the owner has
/// the card.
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
    let id = str_arg(b, "inviteId")?;
    let token = b["token"].as_str().filter(|t| !t.is_empty());
    let id_token = b["idToken"].as_str().filter(|t| !t.is_empty());
    if token.is_none() && id_token.is_none() {
        bail!("`token` or `idToken` is required");
    }
    // F2: a revoked person proves nothing, and opens no card that would outlive their undo.
    if suspended_any(hub, &person).await {
        return Err(refused("This person's access is paused."));
    }
    let membership = hub.store.memberships()?.into_iter().find(|m| m.person_id == person && m.invite_id == id);
    let stored = hub.store.invite(id).filter(|i| i.person_id == person);
    let (Some(membership), Some(stored)) = (membership, stored) else {
        return Err(refused("That isn't this invite's token."));
    };
    let seat = |user: &str| -> Result<Value> {
        // The re-check and the write are one transaction: a revoke is before it (it finds nothing) or after it.
        if !hub.store.seat_device(&key, &person, id, user, false)? {
            return Err(refused("This device can't be let in any more."));
        }
        PROOF_ATTEMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
        invite_wait::withdraw_device(hub, &person, &key);
        Ok(json!({"proven": true}))
    };
    if let Some(token) = token {
        let given = crypto::sha256(&[hex(&crypto::sha256(&[token.as_bytes()])).as_bytes()]);
        if !crypto::ct_eq(&crypto::sha256(&[stored.token_hash.as_bytes()]), &given) {
            return Err(refused("That isn't this invite's token."));
        }
        let done = seat(&membership.user_id)?;
        // The rooms the invite names: a failure there is logged and retried at the next prove or start, never the prove's.
        invite_rooms::reconcile(hub.clone()).await;
        return Ok(done);
    }
    let proof = proof_jwt::check(&hub.store, id_token.unwrap_or_default()).await?;
    // The account that signed in is the one that joined this invite, or the proof is someone else's.
    if proof.sub != membership.user_id {
        return Err(refused("That isn't the account that joined this invite."));
    }
    // A checked token is not a guess: it doesn't count against the tries (the app asks again while it waits).
    PROOF_ATTEMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
    let matched = matched_allowed(hub)
        && proof.email_verified
        && proof.email.is_some()
        && proof.email == email_of(hub, id).map(|a| a.trim().to_lowercase());
    if matched {
        let done = seat(&membership.user_id)?;
        invite_rooms::reconcile(hub.clone()).await;
        return Ok(done);
    }
    // Not an address this Mac can prove: the device waits and the owner is asked once for the person.
    let wait = Wait {
        device_key: key,
        person_id: person,
        invite_id: id.to_owned(),
        user_id: membership.user_id,
        email: proof.email,
        provider: proof.provider,
        created_at: now_ms(),
    };
    if !hub.store.wait_put(&wait)? {
        return Err(refused("This device can't wait for a yes any more."));
    }
    invite_wait::open(hub, &wait).await;
    Ok(json!({"proven": false, "waiting": true}))
}
