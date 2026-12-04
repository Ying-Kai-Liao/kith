//! "Ben used your invite" (guest onboarding D2, model/InviteWait.tla): an invited person's device signed in, but not
//! with an address this Mac can prove is the one the invite was sent to. The device stays unproven (it reaches nothing but
//! `proveInvite`) and the owner gets ONE card for the person, a Permission entry in their chat (`data.inviteWait`, the
//! `room_invite` pattern: no card row, answered through `respondPermission`):
//!
//! > Ben used your invite · Signed in as ben@x.com · Google · **Let Ben in** / **Not now**
//!
//! The email and the provider are the ones in the signed token the host checked, never the cloud's word.
//!
//! The rules the model checks, and where each is held:
//! - **the yes re-checks and seats in one step** ([`Store::seat_device`]): the device is still waiting, their membership
//!   and the invite still stand, and nothing is revoked, all in one transaction, so a revoke is before it or after it;
//! - **the yes seats only the device the card names** (`inviteWait.device`), never "whoever waits";
//! - **a revoke withdraws the card** ([`withdraw_person`], from `cut_off`) and `suspend_person` drops the waiting marks, so
//!   an undo brings the device back unproven, not waiting and with no card;
//! - **at most one open card per person**, checked and written under [`ONE_AT_A_TIME`];
//! - **Not now removes the membership in this host's own record in the same step** ([`Store::wait_not_now`]) and in the
//!   cloud (queued, retried): the cloud's copy lags, and a host that still read it as live would let a re-approved device
//!   prove again.

use crate::hub::Hub;
use crate::remote::core_revokes::held;
use crate::remote::push::{self, AlertKind};
use crate::store::{Entry, EntryKind, Lane, NotNow, Wait};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::sync::Arc;

/// One open, one answer, one withdraw at a time: "no card is open for them" and "post one" are a check then a write.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const WORDS_GONE: &str = "They aren't waiting any more.";
const CHANGED: &str = "Things changed since this card was made; they will ask again.";

/// The open cards, and the person each is for.
fn pending(hub: &Hub) -> Vec<Entry> {
    hub.store.pending_invite_waits()
}

fn person_of(e: &Entry) -> &str {
    e.data["inviteWait"]["person"].as_str().unwrap_or_default()
}

fn provider_name(p: &str) -> String {
    match p.to_lowercase().as_str() {
        "google" => "Google".into(),
        "apple" => "Apple".into(),
        "github" => "GitHub".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

/// The card's words and answers.
fn card(chat: &str, name: &str, w: &Wait, seated: bool) -> Value {
    let signed = match (&w.email, &w.provider) {
        (Some(e), Some(p)) => format!("Signed in as {e} · {}", provider_name(p)),
        (Some(e), None) => format!("Signed in as {e}"),
        (None, Some(p)) => format!("Signed in with {}", provider_name(p)),
        (None, None) => "Signed in".to_owned(),
    };
    json!({
        "author": chat, "approver": "owner", "person": w.person_id, "personName": name,
        "title": if seated { format!("{name} signed in on a new device") } else { format!("{name} used your invite") },
        "detail": if seated {
            format!("{signed}. Let this device in, or not now.")
        } else {
            format!("{signed}. Let {name} in, or not now.")
        },
        "toolKind": "inviteWait", "status": "pending",
        "options": [
            {"optionId": "allow", "name": if seated { "Let this device in".to_owned() } else { format!("Let {name} in") }, "kind": "inviteWait"},
            {"optionId": "notnow", "name": "Not now", "kind": "inviteWait"},
        ],
        "inviteWait": {
            "person": w.person_id, "device": w.device_key, "invite": w.invite_id, "user": w.user_id,
            "email": w.email, "provider": w.provider,
            // What the card's words and its answer are for; asked again when it is not so any more at the answer.
            "seated": seated,
        },
    })
}

fn close(hub: &Hub, e: &Entry, status: &str, selected: &str, outcome: Option<&str>) {
    let mut data = e.data.clone();
    data["status"] = status.into();
    data["selected"] = selected.into();
    if let Some(o) = outcome {
        data["outcome"] = o.into();
    }
    hub.set_entry(&e.id, &data);
}

/// The card is no longer true: closed, and says so on it.
fn ask_again(hub: &Hub, e: &Entry, why: &str) -> Value {
    close(hub, e, "cancelled", "", Some(why));
    json!({"closed": true})
}

/// The chat the card goes in: the owner's chat with the first agent the invite gave, else any chat of theirs.
fn chat_of(hub: &Hub, invite: &str) -> crate::store::BotConfig {
    let agent = hub.store.invite(invite).and_then(|i| i.agents.keys().next().cloned()).unwrap_or_default();
    super::chat_for(hub, "", &agent)
}

/// Opens the person's card for `w` unless one is open already (a second waiting device of theirs waits without one, and
/// asks again when it next proves). Shown only while the device is still waiting, also after the card is posted.
pub async fn open(hub: &Arc<Hub>, w: &Wait) {
    let _one = ONE_AT_A_TIME.lock().await;
    if hub.store.wait_of(&w.device_key).is_none() || pending(hub).iter().any(|e| person_of(e) == w.person_id) {
        return;
    }
    let chat = chat_of(hub, &w.invite_id);
    let name = hub.store.person(&w.person_id).map_or_else(|| w.person_id.clone(), |p| p.name);
    let data = card(&chat.id, &name, w, hub.store.membership_seated(&w.person_id, &w.invite_id));
    let Some(entry) = hub.add_entry(&Lane::main(&chat.id), EntryKind::Permission, hub.store.max_turn(&chat.id), &data)
    else {
        tracing::warn!(person = w.person_id, "couldn't post the invite card; the device keeps waiting");
        return;
    };
    // A revoke between the check above and the post took the waiting mark and found no card to withdraw: close it here.
    if hub.store.wait_of(&w.device_key).is_none() {
        close(hub, &entry, "cancelled", "", Some("They no longer have access."));
        return;
    }
    let mut target = chat.clone();
    target.person = None;
    push::notify(
        hub,
        &target,
        Some(&chat.id),
        &format!("{name} used your invite"),
        "Open Kith to let them in.",
        AlertKind::NeedsInput,
    );
}

/// The owner's answer (`respondPermission`). Answered once however many devices send it. The lock is held for the store
/// step only (check, write, close), never across the core, the cloud or kith-auth.
pub async fn respond(hub: &Arc<Hub>, card: &Entry, option: Option<&str>, by: &str) -> Result<Value> {
    if by != "owner" {
        bail!("Only the owner answers this.");
    }
    let still_pending = |hub: &Hub| hub.store.entry(&card.id).filter(|h| h.data["status"] == "pending");
    let Some(first) = still_pending(hub) else { return Ok(json!({"closed": true})) };
    let a = first.data["inviteWait"].clone();
    let text = |k: &str| a[k].as_str().unwrap_or_default().to_owned();
    let (person, device, invite, user) = (text("person"), text("device"), text("invite"), text("user"));
    let seated_then = a["seated"].as_bool().unwrap_or(false);
    match option.unwrap_or("notnow") {
        "allow" => {
            // Every id the host may hold them under: one revoked under a former id is revoked. Asked before the lock.
            let Ok(ids) = held(&person).await else {
                bail!("This computer couldn't check who they are; try again.");
            };
            let one = ONE_AT_A_TIME.lock().await;
            let Some(e) = still_pending(hub) else { return Ok(json!({"closed": true})) };
            if seated_then != hub.store.membership_seated(&person, &invite) {
                return Ok(ask_again(hub, &e, CHANGED));
            }
            if ids.ids.iter().any(|id| hub.store.is_suspended(id)) {
                return Ok(ask_again(hub, &e, "They no longer have access."));
            }
            // The re-check and the seat are one transaction; the card's device is the one named, nobody else.
            if !hub.store.seat_device(&device, &person, &invite, &user, true)? {
                return Ok(ask_again(hub, &e, WORDS_GONE));
            }
            close(hub, &e, "answered", "allow", None);
            drop(one);
            hub.auth_changed();
            // The rooms the invite names join whoever has proved it.
            crate::chat::invite_rooms::reconcile(hub.clone()).await;
            Ok(json!({"seated": true}))
        }
        "notnow" => {
            let one = ONE_AT_A_TIME.lock().await;
            let Some(e) = still_pending(hub) else { return Ok(json!({"closed": true})) };
            let Some(done) = hub.store.wait_not_now(&device, &person, &invite, seated_then)? else {
                return Ok(ask_again(hub, &e, WORDS_GONE));
            };
            if done == NotNow::Changed {
                return Ok(ask_again(hub, &e, CHANGED));
            }
            close(hub, &e, "answered", "notnow", None);
            drop(one);
            hub.auth_changed();
            match done {
                // A new device of a seated member: that device goes, the person stays as they were.
                NotNow::Device { grant_id } => {
                    if let Some(grant) = grant_id {
                        tokio::spawn(crate::remote::cloud::revoke_grant(hub.clone(), grant));
                    }
                }
                // A first-time invitee: the host's own record is already clear; the cloud hears it now or on a later
                // pull, and their devices and account binding go as when a membership ends.
                NotNow::Changed => {}
                NotNow::Person { gone, grant_id } => {
                    if let Some(grant) = grant_id {
                        tokio::spawn(crate::remote::cloud::revoke_grant(hub.clone(), grant));
                    }
                    for m in &gone {
                        crate::remote::members::queue_revoke(&hub.store, &m.membership_id);
                    }
                    crate::remote::members::retry_revokes(hub).await;
                    let bin = crate::remote::account::bin().await;
                    if let Err(e) = crate::remote::members::end_access(hub, bin.as_deref(), &person).await {
                        tracing::warn!(
                            error = format!("{e:#}"),
                            person,
                            "couldn't finish ending an invite that was said not now to"
                        );
                    }
                }
            }
            Ok(json!({}))
        }
        _ => bail!("That isn't one of the choices on this card."),
    }
}

/// Closes every open card whose device's waiting no longer stands (its membership ended, the invite was revoked, the
/// device was removed or approved again). Run on the card poll and when a membership ends. Under the same lock as an
/// answer, and skipped for a tick when that is busy; the cards are read BEFORE the waiting rows, so a card posted after
/// the first read is never judged by rows read before it; and a card is closed only if it is still pending when it is
/// written ([`close_if_pending`]), so a card an answer has just closed is never overwritten.
pub fn sweep(hub: &Hub) {
    let Ok(_one) = ONE_AT_A_TIME.try_lock() else { return };
    let cards = pending(hub);
    let standing = hub.store.waits_standing();
    for e in cards {
        let device = e.data["inviteWait"]["device"].as_str().unwrap_or_default();
        if !standing.iter().any(|w| w == device) {
            close_if_pending(hub, &e.id, WORDS_GONE);
        }
    }
}

/// Closes the card `id` only when it is still pending, from its CURRENT data: an answer's own close is never overwritten
/// by a stale copy.
fn close_if_pending(hub: &Hub, id: &str, why: &str) {
    if let Some(e) = hub.store.entry(id).filter(|e| e.data["status"] == "pending") {
        close(hub, &e, "cancelled", "", Some(why));
    }
}

/// Test: the lock an answer or a sweep takes, held by the test.
#[cfg(test)]
pub async fn hold_for_test() -> tokio::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().await
}

/// A revoke or a removal of the person (under `person`, called once per held id): their open card closes. Without the
/// lock: it runs inside a revoke, and [`open`] looks again after it posts.
pub fn withdraw_person(hub: &Hub, person: &str) {
    // An answer in flight holds the lock and closes its own card; the sweep closes whatever its row no longer backs.
    let Ok(_one) = ONE_AT_A_TIME.try_lock() else { return };
    for e in pending(hub).into_iter().filter(|e| person_of(e) == person) {
        close_if_pending(hub, &e.id, "They no longer have access.");
    }
}

/// `device` was seated some other way (it showed the invite's token, or an address matched): a card that names it is done.
pub fn withdraw_device(hub: &Hub, person: &str, device: &str) {
    let Ok(_one) = ONE_AT_A_TIME.try_lock() else { return };
    for e in pending(hub).into_iter().filter(|e| person_of(e) == person && e.data["inviteWait"]["device"] == device) {
        close_if_pending(hub, &e.id, "They are in.");
    }
}
