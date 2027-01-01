//! HTTP API: `POST /api/<method>` commands + `GET /events` SSE for this computer's own
//! apps and helpers (loopback + `Authorization: Bearer <token>`), and `GET /channel`, the
//! direct end-to-end encrypted channel phones use (see `channel`).

// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod access_core_tests;
// O5b: the migration's re-point through a real core daemon (shares access_core_tests' Core).
mod accounts;

/// Reads the accounts into the cache once the host is up.
pub async fn warm_accounts() {
    accounts::warm().await;
}

mod agent_rules;
pub mod authority;
#[cfg(test)]
pub(crate) mod authority_props;
mod backups;
#[cfg(test)]
#[cfg(unix)]
mod migrate_core_tests;
mod plain;
// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod bot_guests_tests;
pub mod botguests;
// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod botguests_props;
pub(crate) mod bots;
mod calls;
mod cards;
#[cfg(test)]
mod contract_tests;
// Unix-only until W22b: built on the Unix-only Keychain stand-in (kith_kernel::secrets, split in W22a).
#[cfg(test)]
#[cfg(unix)]
mod core_revokes_tests;
mod delegations;
pub mod devices;
#[cfg(test)]
mod error_tests;
mod events;
mod feed;
pub(crate) mod files;
#[cfg(test)]
mod files_tests;
mod folders;
mod guest_routines;
// Unix-only until W22b: a real core daemon holds authority.
#[cfg(test)]
mod guest_files_tests;
#[cfg(test)]
#[cfg(unix)]
mod guest_routines_tests;
// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod guard_props;
mod host;
mod http;
pub(crate) mod invite_preview;
mod invite_proof;
#[cfg(test)]
mod invite_rooms_tests;
pub(crate) mod invite_undo;
mod kith_info;
mod kith_new;
pub(crate) mod kith_schedules;
pub(crate) mod kith_tools;
mod known_agent;
pub mod local;
mod marketplace;
pub(crate) mod native_export;
// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod native_guard_tests;
mod peers;
pub(crate) mod person_agents;
mod person_chats;
pub(crate) mod share;
// Unix-only like `revoke_tests`, whose rig it shares: a real kith-auth and a guest binding (W22b).
#[cfg(test)]
#[cfg(unix)]
mod connector_access_tests;
#[cfg(test)]
#[cfg(unix)]
mod contact_tests;
// Unix-only like `contact_tests`, whose rig it shares.
#[cfg(test)]
#[cfg(unix)]
mod owner_change_tests;
// Unix-only like `contact_tests`, whose rig it shares.
#[cfg(test)]
#[cfg(unix)]
mod owner_join_tests;
#[cfg(test)]
mod peers_tests;
// Unix-only like `contact_tests`, whose rig it shares.
#[cfg(test)]
mod invite_proof_tests;
#[cfg(test)]
mod invite_undo_tests;
#[cfg(test)]
mod leave_tests;
pub(crate) mod people;
#[cfg(test)]
mod people_tests;
#[cfg(test)]
#[cfg(unix)]
mod person_agents_tests;
#[cfg(test)]
#[cfg(unix)]
mod person_chat_tests;
mod project_files;
#[cfg(test)]
mod project_files_tests;
#[cfg(test)]
mod proof_tests;
#[cfg(test)]
mod push_tests;
mod remote;
#[cfg(test)]
mod share_tests;
// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod revoke_tests;
#[cfg(test)]
pub(crate) mod rig;
pub mod roles;
pub mod welcome;
// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
mod catch_up_tests;
#[cfg(test)]
#[cfg(unix)]
mod group_project_tests;
mod member_reads;
pub(crate) use member_reads::avatar;
#[cfg(test)]
mod member_reads_tests;
mod member_work;
#[cfg(test)]
mod member_work_tests;
mod my_accounts;
#[cfg(test)]
#[cfg(unix)]
mod my_accounts_tests;
#[cfg(test)]
#[cfg(unix)]
mod roles_props;
#[cfg(test)]
mod roles_tests;
#[cfg(test)]
#[cfg(unix)]
mod room_alert_tests;
#[cfg(test)]
mod room_facts_tests;
#[cfg(test)]
mod room_files_tests;
#[cfg(test)]
mod room_hold_tests;
#[cfg(test)]
#[cfg(unix)]
mod room_invite_tests;
mod room_member;
#[cfg(test)]
mod room_member_controls_tests;
#[cfg(test)]
mod room_member_tests;
#[cfg(test)]
mod room_names_tests;
mod room_people;
#[cfg(test)]
mod room_people_tests;
#[cfg(test)]
mod room_photo_tests;
#[cfg(test)]
mod room_pointer_tests;
#[cfg(test)]
mod room_roles_tests;
#[cfg(test)]
mod upload_errors_tests;
#[cfg(test)]
mod welcome_tests;
// Unix-only until W22b: built on the Unix-only Keychain stand-in (kith_kernel::secrets, split in W22a).
#[cfg(test)]
#[cfg(unix)]
mod room_points_props;
// Unix-only until W22b: built on the Unix-only Keychain stand-in (kith_kernel::secrets, split in W22a).
#[cfg(test)]
#[cfg(unix)]
mod room_rename_tests;
#[cfg(test)]
mod room_send_tests;
// Unix-only until W22b: built on the Unix-only Keychain stand-in (kith_kernel::secrets, split in W22a).
#[cfg(test)]
#[cfg(unix)]
mod room_secrets_props;
#[cfg(test)]
mod room_turn_tests;
#[cfg(test)]
mod room_withdraw_tests;
mod scratch;
mod work;
#[cfg(test)]
mod work_topic_tests;
// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
mod stepped_e2e_tests;
mod threads;

pub use events::{events_stream, term_events};
pub use http::router;

use crate::api::devices::{Caller, Forbidden, NotAllowed, Principal};
use crate::hub::Hub;
use crate::market;
use anyhow::{Result, anyhow};
use axum::http::StatusCode;
use serde_json::Value;
use std::ops::ControlFlow;
use std::sync::Arc;

/// `POST /api/<method>` with a method this host doesn't know (404, not 400).
#[derive(Debug)]
struct UnknownMethod;

impl std::fmt::Display for UnknownMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("unknown method")
    }
}

impl std::error::Error for UnknownMethod {}

/// HTTP status and message for a failed call; channels send the same pair in `err`.
pub fn error_status(e: &anyhow::Error) -> (StatusCode, String) {
    if e.is::<UnknownMethod>() {
        (StatusCode::NOT_FOUND, e.to_string())
    } else if e.is::<Forbidden>() || e.is::<NotAllowed>() {
        (StatusCode::FORBIDDEN, e.to_string())
    } else if e.is::<crate::remote::cloud::Conflict>()
        || e.is::<crate::terminal::HeldByWriter>()
        || e.is::<crate::terminal::TerminalBusy>()
    {
        (StatusCode::CONFLICT, e.to_string())
    } else if let Some(bot) = e.downcast_ref::<botguests::BotError>() {
        (StatusCode::from_u16(bot.status).unwrap_or(StatusCode::BAD_REQUEST), bot.message.clone())
    } else if let Some(said) = e.downcast_ref::<plain::Plain>() {
        (StatusCode::BAD_REQUEST, said.0.to_owned())
    } else {
        // `{:#}` keeps the context chain ("starting `npx …`: No such file or directory").
        (StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

/// A stable machine word for a failed call from a bot guest (`err.code`, docs/kith-bot-guests.md 5.6); None for
/// everyone else's errors, and apps ignore it.
pub fn error_code(e: &anyhow::Error) -> Option<&'static str> {
    e.downcast_ref::<botguests::BotError>().map(|bot| bot.code.as_str())
}

fn str_arg<'a>(b: &'a Value, k: &str) -> Result<&'a str> {
    b[k].as_str().ok_or_else(|| anyhow!("`{k}` is required"))
}

/// The actor a built-in tool call came from (`actor`, set by `mcp.rs`), when it is one of `bot`'s; else its own chat's.
fn actor_arg<'a>(b: &'a Value, bot: &'a str) -> &'a str {
    b["actor"].as_str().filter(|a| crate::agent::bot::bot_of(a) == bot).unwrap_or(bot)
}

/// What a guest sees instead of an internal error: the real chain (paths, command lines, kith-auth's stderr) goes to
/// the host log under the same `id`.
#[derive(Debug)]
struct Hidden(String);

impl std::fmt::Display for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Something went wrong on the host. (ref {})", self.0)
    }
}

impl std::error::Error for Hidden {}

/// A refusal written for the person who reads it (a call that is gone or already settled): guests see its text (400).
#[derive(Debug)]
pub struct UserError(pub String);

impl std::fmt::Display for UserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UserError {}

/// Errors written for the person who sees them keep their text; everything else is internal.
fn user_facing(e: &anyhow::Error) -> bool {
    e.is::<UnknownMethod>()
        || e.is::<UserError>()
        || e.is::<Forbidden>()
        || e.is::<NotAllowed>()
        || e.is::<crate::hub::PostRefused>()
        || e.is::<crate::remote::cloud::Conflict>()
        || e.is::<crate::terminal::HeldByWriter>()
        || e.is::<crate::terminal::TerminalBusy>()
        || e.is::<botguests::BotError>()
        || e.is::<crate::agent::hq::Refused>()
        || e.is::<crate::agent::backups::NoAccount>()
}

/// Owner calls keep the full error text except words of the plumbing (`plain::leaks`: kith-auth's passthrough, the core's
/// method list), which show one plain sentence with the error still under it; anyone else gets only what `user_facing` allows.
fn hide_internals(owner: bool, method: &str, r: Result<Value>) -> Result<Value> {
    match r {
        // The owner keeps the text of an error, except words of the plumbing (kith-auth, the core's method list): those
        // go to the log and the app shows one plain sentence.
        Err(e) if owner && !user_facing(&e) && plain::leaks(&format!("{e:#}")) => {
            tracing::warn!(method, "call failed: {e:#}");
            Err(e.context(plain::Plain(plain::sentence(method))))
        }
        Err(e) if !owner && !user_facing(&e) => {
            let id = uuid::Uuid::new_v4().simple().to_string()[..8].to_owned();
            tracing::warn!(%id, method, "call failed for a guest: {e:#}");
            Err(Hidden(id).into())
        }
        other => other,
    }
}

/// Runs one API method for `caller` (permissions per spec §6.6); a guest's internal errors are replaced (`Hidden`).
pub async fn dispatch(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<Value> {
    let owner = matches!(devices::principal(&hub.store, caller), Principal::Owner);
    hide_internals(owner, method, run_dispatch(hub, caller, method, b).await)
}

async fn run_dispatch(hub: &Arc<Hub>, caller: &Caller, method: &str, mut b: Value) -> Result<Value> {
    // Never taken from a client: only `member_call` says that a call is a person's in a room.
    if let Some(o) = b.as_object_mut() {
        o.remove("asRoomPerson");
    }
    let permitted = devices::permit(caller, method);
    // Guests are parked on Windows: a person's call (member_call, proveInvite too) and a bot guest's (bot_call) stop here,
    // before the audit row, the guard or any method. A guest stored in a store copied from a Mac gets this, not a crash.
    if cfg!(windows)
        && matches!(
            devices::principal(&hub.store, caller),
            Principal::Member(_) | Principal::Unproven(_) | Principal::Bot { .. } | Principal::BotPending(_)
        )
    {
        return Err(NotAllowed(kith_kernel::GUESTS_NOT_ON_WINDOWS.into()).into());
    }
    match devices::principal(&hub.store, caller) {
        Principal::Owner => {
            permitted?;
            // Never taken from a client: only `member_call` says who is a guest.
            if let Some(o) = b.as_object_mut() {
                o.remove("asMember");
            }
        }
        Principal::Nobody => return Err(Forbidden.into()),
        Principal::Member(person) => return member_call(hub, caller, &person, true, method, b, permitted).await,
        Principal::Unproven(person) => return member_call(hub, caller, &person, false, method, b, permitted).await,
        bot @ (Principal::Bot { .. } | Principal::BotPending(_)) => {
            return botguests::bot_call(hub, caller, bot, method, b, permitted).await;
        }
        Principal::Peer(computer) => return peers::peer_call(hub, caller, &computer, method, &b, permitted).await,
    }
    let observed = crate::analytics::observe_call(hub, caller, method, &b);
    let result = route(hub, caller, method, b).await;
    if result.is_ok()
        && let Some((event, properties)) = observed
    {
        crate::analytics::capture(hub, event, properties);
    }
    result
}

/// Methods that only read the public connector list.
const CATALOG_READS: [&str; 4] = ["connectors", "marketConnectors", "connectorInfo", "kithConnectorsAvailable"];

async fn route(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<Value> {
    crate::samples::refuse(hub, method, &b)?;
    let needs_vault = method.contains("onnector")
        || method.starts_with("composio")
        || method == "setComposioKey"
        || method.starts_with("credential")
        // The on-computer voice needs no key.
        || (method.starts_with("voice") && !method.starts_with("voiceLocal"))
        || method == "setVoiceKey"
        || matches!(method, "agentAuth" | "agentAuthenticate" | "setAgentEnv");
    // Reading the public connector list needs no secret: it answers from the catalog in serve.db, with the core
    // stopped. Only until the catalog exists (the first start after an upgrade) does it still open the vault, which
    // builds it. Anything that writes or reads a secret is not on this list and unlocks as before.
    let from_catalog = CATALOG_READS.contains(&method) && market::catalog::read(&hub.store).is_ok_and(|c| c.is_some());
    if needs_vault && !from_catalog {
        market::vault::unlock(hub.clone()).await?;
    }
    if method == "readFile" {
        return files::read(hub, &b).await;
    }
    if let Some(answer) = crate::chat::topics::call(hub, method, &b) {
        return answer;
    }
    // Each method group answers its own methods and hands the body back otherwise.
    let b = match host::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    if method == "feedRoute" {
        return feed::route(&b).await;
    }
    let b = match feed::call(hub, method, b)? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match work::call(hub, method, b)? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match project_files::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match person_chats::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match folders::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match accounts::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match agent_rules::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match backups::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match kith_info::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match kith_schedules::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match kith_tools::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match marketplace::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match calls::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match cards::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match room_people::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match crate::team::api::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match room_member::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match crate::chat::room_photo::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match member_reads::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match my_accounts::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match guest_routines::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match member_work::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match bots::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match kith_new::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match native_export::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match scratch::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match delegations::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match threads::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match people::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match botguests::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match peers::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    match remote::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => Ok(v),
        ControlFlow::Continue(_) => Err(UnknownMethod.into()),
    }
}

/// A call from an invited person: the device check, then the allow-list and the chat checks, every one audited, then
/// the method itself with its answer shaped for them.
async fn member_call(
    hub: &Arc<Hub>,
    caller: &Caller,
    person: &str,
    proven: bool,
    method: &str,
    mut b: Value,
    permitted: Result<(), Forbidden>,
) -> Result<Value> {
    // Who is asking, set here so a client can't claim to be someone else (see `threads::resolve_citation`).
    if matches!(method, "resolveCitation" | "respondPermission" | "retrySend") {
        b["asPerson"] = person.into();
    }
    if let Some(o) = b.as_object_mut() {
        o.remove("asMember");
        o.remove("asRoomPerson");
    }
    // A call on a group room is the person's own, read and written by the room's rules (`chat::room_post`).
    if proven && roles::room_named(hub, method, &b).is_some() {
        b["asRoomPerson"] = person.into();
    }
    if method == "upload" {
        b["asMember"] = person.into();
    }
    let verdict = match permitted {
        Ok(()) => roles::guard(hub, person, proven, method, &b).await,
        Err(e) => Err(e.into()),
    };
    let target = roles::target_of(&b);
    let outcome = match verdict {
        Ok(()) => route(hub, caller, method, b).await,
        Err(e) => Err(e),
    };
    // A refused call is logged as denied. The proof call is allowed to every unproven device but only counts when it checks out.
    let allowed = outcome.is_ok()
        || (method != "proveInvite" && !matches!(&outcome, Err(e) if e.is::<NotAllowed>() || e.is::<Forbidden>()));
    hub.store.audit_add(person, caller.device_key(), method, target.as_deref(), allowed);
    let outcome = outcome?;
    // The projects list is cut to what they may work in now: their shares and their groups' (`agent::project_access`).
    let mut shaped = if method == "projects" {
        roles::shape_projects(outcome, &crate::agent::project_access::allowed(&hub.store, person).await)
    } else {
        roles::shape(hub, person, method, outcome)
    };
    if method == "hello" && shaped.is_object() {
        shaped["grantedAgents"] = roles::granted_agents(hub, person).await.into();
        // The member's app asks this computer whether Leave works here: a flag, no access (`shape` keeps names and keys only).
        shaped["memberLeave"] = true.into();
    }
    #[cfg(test)]
    answers_as_the_contract_says(if proven { "member" } else { "unproven" }, method, &shaped);
    Ok(shaped)
}

/// Under test, every answer an invited person or a bot gets is what the host RPC contract
/// (serve/contract/host/contract.json) says its method answers `who` with: the strict producer check, so a field or
/// word the contract doesn't name fails the test that sent it.
#[cfg(test)]
pub(super) fn answers_as_the_contract_says(who: &str, method: &str, answer: &Value) {
    use kith_wire::{check::Mode, rpc::SCHEMA};
    let m = SCHEMA.method(method).filter(|m| m.who.contains(&who));
    let m = m.unwrap_or_else(|| panic!("{method} answered a {who} but the host contract doesn't open it to one"));
    let problems = SCHEMA.check(m.result, answer, Mode::Producer);
    assert_eq!(problems, Vec::<String>::new(), "{method} answered a {who} outside the host contract:\n{answer:#}");
}
