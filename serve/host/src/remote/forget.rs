//! Forgetting a person whole: the one removal a fresh start of a contact (people share C2) and a leave (design
//! 2026-12-07-leave) both use. Contract (the architect's):
//!
//! 1. It acts on EVERY id the person is held under (`core_revokes::held`). If the ids can't be read it refuses and
//!    changes nothing: no guess, no fallback to one id.
//! 2. It runs inside the caller's `AUTH_WRITES` hold, in the same locked pull step, before `apply_revoked`. It never
//!    takes the lock itself (so it can't call `members::end_access`, whose `kith-auth handle` writes lock; what that
//!    does is done here in the open).
//! 3. It removes everything: the person (`kith-auth person --rm`, the core's `person_remove`, which retires the id),
//!    their lends, bots, devices (the set-aside ones too), memberships (set-aside too), open invites (revoked in the
//!    cloud), task grants, asks, claims, room stays and owed cuts.
//! 4. It is idempotent: a second run, or a rerun after a crash part-way, finishes without error. The host's rows go
//!    first and the core's removal last, so a crash leaves the core still naming the person and the rerun can read
//!    their ids again. The rerun comes by itself: the person is marked as being forgotten before anything changes
//!    and the mark is cleared only once the core's removal succeeded; the pull reads the marks (`people_to_forget`),
//!    so a failed or crashed `--rm` is retried even though the rows that first called for the forget are gone.
//! 5. It only narrows: it never un-revokes or restores anything.

use super::{cloud, core_revokes, members};
use crate::api::{botguests, people};
use crate::chat::room_people;
use crate::hub::Hub;
use anyhow::{Context, Result};
use kith_wire::cloud::path;
use serde_json::json;
use std::path::Path;

/// Forgets `person` (and every other id they are held under) whole. The caller holds `AUTH_WRITES`.
pub(crate) async fn forget_whole(hub: &Hub, bin: &Path, person: &str) -> Result<()> {
    let held = core_revokes::held(person)
        .await
        .with_context(|| format!("couldn't read the ids {person} is held under, so nothing was changed"))?;
    tracing::info!(person, ids = held.ids.len(), "a person is forgotten whole");
    hub.store.mark_forgetting(person).with_context(|| format!("couldn't mark {person} as being forgotten"))?;
    // First, while the core still names them: their own accounts are marked closing and their rows dropped (the sweep then
    // deletes the tokens). A failure refuses the forget with nothing changed but the mark, so the next pull retries it;
    // done last, a crash would leave live accounts nobody is owed.
    for id in &held.ids {
        crate::market::own_accounts::end_marks(&crate::market::own_accounts::RealCore, id)
            .await
            .with_context(|| format!("couldn't end {id}'s own accounts, so nothing was changed"))?;
    }
    // Their turns stop, their devices and set-aside rows are cut and their asks and claims end, under every id.
    for id in &held.ids {
        people::cut_off(hub, id).await;
    }
    // Their stays in group rooms, so the room reads that they left. A room that is gone has nothing to change.
    for id in &held.ids {
        for room in hub.store.rooms_with_person(id) {
            if let Err(e) = room_people::remove_held(hub, &room, &held) {
                tracing::warn!(error = format!("{e:#}"), person = id, room, "couldn't end a forgotten person's stay");
            }
        }
    }
    // Their bot guests, then every row of theirs; the cloud learns of the invites that were still open.
    let mut open = Vec::new();
    for id in &held.ids {
        botguests::AUTH_HELD.scope(true, botguests::revoke_owned_by(hub, id, "person")).await;
        open.extend(hub.store.forget_person_rows(id)?);
    }
    for invite in open {
        match cloud::post(hub, &path::host_revoke_invite(&invite), &json!({})).await {
            Ok(_) => {}
            // Used or gone there already: nothing to cut.
            Err(e) if cloud::refused_with(&e, 404) || cloud::refused_with(&e, 409) => {}
            Err(e) => tracing::warn!(error = format!("{e:#}"), invite, "couldn't revoke a forgotten person's invite"),
        }
    }
    // With their rows gone these end for good, not kept for an undo.
    for id in &held.ids {
        crate::cards::withdraw_person(hub, id, None);
        core_revokes::clear_owed(hub, id).await;
    }
    people::sweep_asks(hub, &held.ids).await;
    botguests::sweep_claims(hub, held.ids.clone(), false).await;
    // Last: the person themself. Whatever id still names them in the core is removed (and so retired).
    for id in &held.ids {
        if members::auth_person(bin, id).await?.is_some() {
            crate::api::authority::run_auth(bin, &["person", id, "--rm"])
                .await
                .with_context(|| format!("couldn't remove {id} from the Kith core"))?;
        }
    }
    hub.store.clear_forgetting(person)?;
    hub.auth_changed();
    Ok(())
}

/// Forgets every person of an earlier start of their account's contact (C2), and finishes every forget still marked.
/// The caller holds `AUTH_WRITES`: the pull takes it for this, and `shareAgent` runs it again under its own hold,
/// because the base can move between the pull's write of the contacts and the share's lock (model B7). A failure is
/// the caller's to handle: the person stays, marked, and the next pull tries again.
pub(crate) async fn forget_stale_held(hub: &Hub, bin: &Path) -> Result<()> {
    for person in hub.store.people_to_forget()? {
        tracing::info!(person, "a person of an earlier start, or a forget left unfinished, is forgotten whole");
        forget_whole(hub, bin, &person)
            .await
            .with_context(|| format!("couldn't forget {person}, a lend of an earlier start"))?;
    }
    Ok(())
}
