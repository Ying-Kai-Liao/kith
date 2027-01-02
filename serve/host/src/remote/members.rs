//! Invited people, from the cloud's side: which accounts it lists as members of this computer. The cloud only records
//! who accepted which invite; this host decides. It honours a membership only when its invite is one this host made
//! and still has open, binds the account to that invite's kith-auth person, and drops the person's devices when the
//! cloud stops listing the membership.

use super::account;
use crate::LockExt;
use crate::chat::names;
use crate::hub::Hub;
use crate::store::{Membership, Store, now_ms};
use anyhow::{Context, Result};
use kith_wire::cloud::{HostContact, path};
use serde::Deserialize;
use serde_json::json;
use std::path::Path;
use std::sync::Mutex;

/// kv: membership ids the cloud has not yet confirmed as revoked (JSON array).
const PENDING_REVOKES: &str = "membership_revokes";

/// One active membership of `GET /v1/host/state`: the cloud contract's `Membership`.
pub use kith_wire::cloud::Membership as Listed;

/// Applies the cloud's membership list. `None` (an older cloud that doesn't list them) changes nothing. A problem with
/// the list is logged and the next pull tries again; a binding that could not be stamped with its contact's epoch fails
/// the pull, so this host stays out of sync instead of serving a lend it cannot date against the contact's base.
pub async fn sync(hub: &Hub, listed: Option<&[Listed]>, owner_uid: Option<&str>) -> Result<()> {
    let bin = account::bin().await;
    if let Some(listed) = listed
        && let Err(e) = apply(hub, bin.as_deref(), listed, owner_uid).await
    {
        tracing::warn!(error = format!("{e:#}"), "couldn't apply the cloud's memberships");
    }
    // Every pass, even from a cloud that lists no memberships: a binding made under no epoch (new, or from before
    // contacts) takes its contact's current one, which `apply_revoked_and_contacts` has just written (§4.1).
    hub.store.stamp_memberships().context("couldn't stamp account bindings with their contact's epoch")?;
    // Every pass, whatever changed (or whether the cloud lists memberships at all): a request of a person with no
    // membership here is dead.
    super::cloud::deny_without_membership(hub).await;
    // The host's 5-minute state pull is the sweep of invites that ran out unused; beside the pull, which it never holds up.
    if let Some(shared) = hub.shared() {
        tokio::spawn(async move { crate::api::invite_undo::sweep_expired(&shared).await });
    }
    if listed.is_none() {
        return Ok(());
    }
    if let Some(bin) = bin.as_deref() {
        forget_removed(hub, bin).await;
    }
    refresh_mirror(hub).await;
    if let Err(e) = hub.store.audit_prune(now_ms()) {
        tracing::warn!(error = format!("{e:#}"), "couldn't prune the audit log");
    }
    Ok(())
}

/// A person removed while revoked (kith-auth `--rm`, or the owner dropping them from the list) no longer exists to be
/// undone: what the revoke kept (device keys, invite token hashes) goes with them, whichever way they were removed.
async fn forget_removed(hub: &Hub, bin: &Path) {
    let Ok(kept) = hub.store.suspended_people() else { return };
    if kept.is_empty() {
        return;
    }
    // Only when kith-auth answers: a failed read must not look like everyone gone.
    let Ok(people) = auth_people(bin).await else { return };
    for gone in kept.iter().filter(|k| !people.iter().any(|p| &p.id == *k)) {
        tracing::info!(person = gone, "a removed person's kept access goes");
        if let Err(e) = hub.store.forget_suspended(gone) {
            tracing::warn!(error = format!("{e:#}"), person = gone, "couldn't forget what a removed person kept");
        }
        // Their task grants, kept for an undo, go with them.
        crate::cards::withdraw_person(hub, gone, None);
    }
}

/// A kith-auth change that rewrites auth.json, one writer at a time with the owner's own changes (`AUTH_WRITES`).
/// Callers here never hold the lock.
pub(crate) async fn locked_run(bin: &Path, args: &[&str]) -> Result<String> {
    // A switched host sends it to the core (`people.handle`) and never runs kith-auth on the tombstone.
    let _w = crate::api::people::AUTH_WRITES.lock().await;
    crate::api::authority::run_auth(bin, args).await
}

/// A Kith account id as kith-auth takes it. Anything else the cloud sends is not an account.
fn valid_user_id(id: &str) -> bool {
    id.strip_prefix("user_").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()))
}

pub async fn apply(hub: &Hub, bin: Option<&Path>, listed: &[Listed], owner_uid: Option<&str>) -> Result<()> {
    // No member is admitted from the cloud's list on Windows; nothing is written.
    if cfg!(windows) && !listed.is_empty() {
        tracing::warn!("{}", kith_kernel::GUESTS_NOT_ON_WINDOWS);
        return Ok(());
    }
    let known = hub.store.memberships()?;
    for m in listed.iter().filter(|m| !known.iter().any(|k| k.membership_id == m.membership_id)) {
        if !valid_user_id(&m.user_id) || owner_uid == Some(m.user_id.as_str()) {
            tracing::warn!(
                membership = m.membership_id,
                "ignoring a membership with an invalid or the owner's account"
            );
            continue;
        }
        let Some(invite) = hub.store.invite(&m.invite_id).filter(|i| i.open(now_ms())) else {
            // Not ours (or used up, revoked, expired): nothing here grants it, so it stays a name in the cloud.
            tracing::debug!(membership = m.membership_id, "ignoring a membership this computer didn't invite");
            continue;
        };
        // C1: an invite made for one account takes that account only, while its contact is live and still in the start
        // the invite was made in. A mismatch is ignored, as a membership this computer didn't invite is.
        let bound = hub.store.invite_bound(&invite.invite_id);
        if let Some(for_user) = &bound.for_user {
            let in_start =
                hub.store.contact_of_user(&m.user_id).is_some_and(|c| c.live && bound.made_base == Some(c.base));
            // An account the owner holds revoked takes nothing either: lifting the row is the owner's, not an accept's.
            if &m.user_id != for_user || !in_start || stored_revoked(&hub.store).contains(&m.user_id) {
                tracing::warn!(
                    membership = m.membership_id,
                    "ignoring a membership of a bound invite: another account, an ended contact, or an earlier start"
                );
                continue;
            }
        }
        if hub.store.membership_of_user(&m.user_id).is_some() {
            tracing::warn!(membership = m.membership_id, "this account is already a member under another invite");
            continue;
        }
        let Some(bin) = bin else {
            tracing::warn!("kith-auth not found; can't bind an invited account to its person");
            continue;
        };
        // Before the account is bound, so a join that can't be capped stays unjoined and is tried again.
        if let Err(e) =
            locked_run(bin, &["person-cap", &invite.person_id, crate::limits::DEFAULT_PERSON_CAP, "--if-unset"]).await
        {
            tracing::warn!(
                error = format!("{e:#}"),
                person = invite.person_id,
                "couldn't set the monthly limit of a joined person"
            );
            continue;
        }
        if let Err(e) = locked_run(bin, &["handle", &invite.person_id, "kith", &m.user_id]).await {
            tracing::warn!(error = format!("{e:#}"), person = invite.person_id, "couldn't bind the invited account");
            continue;
        }
        if !hub.store.use_invite(&invite.invite_id, now_ms())? {
            // Revoked or used between the check and now.
            locked_run(bin, &["handle", &invite.person_id, "kith", "--rm"]).await.ok();
            continue;
        }
        hub.store.add_membership(&Membership {
            membership_id: m.membership_id.clone(),
            user_id: m.user_id.clone(),
            person_id: invite.person_id.clone(),
            invite_id: invite.invite_id,
            created_at: now_ms(),
        })?;
        tracing::info!(person = invite.person_id, "an invited account joined");
        apply_account_name(hub, &invite.person_id, m.name.as_deref());
        // The person is of the start of the contact they joined in (a fresh start forgets them whole, C2).
        if let Some(c) = hub.store.contact_of_user(&m.user_id)
            && let Err(e) = hub.store.set_person_binding(&invite.person_id, &m.user_id, c.base)
        {
            tracing::warn!(error = format!("{e:#}"), "couldn't bind a person to its contact's start");
        }
        if bound.for_user.is_none() {
            // Someone new: the first account to show the link got in, and the owner learns it here (6.4).
            if let Some(shared) = hub.shared() {
                crate::api::share::joined(&shared, &invite.person_id, m, &invite.agents).await;
            }
        }
    }
    // Every listed member on every pull, not only a new one: an account is often named after it joined.
    let mut renamed = false;
    for m in listed {
        if let Some(person) = hub.store.person_of_membership(&m.membership_id) {
            renamed |= apply_account_name(hub, &person, m.name.as_deref());
        }
    }
    if renamed {
        // Names are read at each read, so the apps only have to read again; no entry's rev moves. No stream is fine.
        let _ = hub.events.send(json!({"type": "resync"}));
    }
    for gone in known.iter().filter(|k| !listed.iter().any(|m| m.membership_id == k.membership_id)) {
        tracing::info!(person = gone.person_id, "membership gone from the cloud; removing the person's devices");
        hub.store.remove_membership(&gone.membership_id)?;
        end_access(hub, bin, &gone.person_id).await?;
    }
    Ok(())
}

/// Keeps the account name the cloud lists for `person`, in this host's own table alone (never the core or kith-auth,
/// which hold the owner's name for them). A blank one (or an older cloud that sends none) never erases it, and a failed
/// write is only logged: a name must not fail the pull. Whether it changed.
fn apply_account_name(hub: &Hub, person: &str, listed: Option<&str>) -> bool {
    let Some(name) = listed.and_then(names::clean) else { return false };
    hub.store.set_account_name(person, &name).unwrap_or_else(|e| {
        tracing::warn!(error = format!("{e:#}"), person, "couldn't keep a person's account name");
        false
    })
}

/// Ends a person's access once a membership of theirs is gone (and already removed from the store). With no membership
/// left, every device goes and the account is unbound; with another still active, its handle is kept (pointed at it) and
/// the gone account's devices fall with their grants. Their agents' memberships and memory stay.
pub async fn end_access(hub: &Hub, bin: Option<&Path>, person: &str) -> Result<()> {
    let remaining: Vec<Membership> = hub.store.memberships()?.into_iter().filter(|m| m.person_id == person).collect();
    let Some(still) = remaining.first() else {
        for d in hub.store.devices_of(person)? {
            hub.revoke_device(&d.key)?;
        }
        // A revoked person keeps their account handle and their bots: an undo, here or on another Mac, finds them by
        // the handle, and their bots are dormant (kith-auth refuses them through their owner), not ended.
        if let Some(bin) = bin
            && revoked_here(bin, person).await
        {
            return Ok(());
        }
        // A removal (not a revoke) is final: what a revoke would have kept goes, and so does everything of theirs that is
        // still running or owed (R5).
        hub.store.forget_suspended(person)?;
        crate::cards::withdraw_person(hub, person, None);
        // Their own connector accounts end with their last membership (the sweep also ends them, level-triggered).
        if let Err(e) =
            crate::market::own_accounts::end_person(&hub.store, &crate::market::own_accounts::RealCore, person).await
        {
            tracing::warn!(
                error = format!("{e:#}"),
                person,
                "couldn't end a gone person's own accounts yet; the sweep will"
            );
        }
        crate::api::people::sweep_asks(hub, &[person.to_owned()]).await;
        crate::api::botguests::sweep_claims(hub, vec![person.to_owned()], false).await;
        // Their bot guests lose their owner with the last membership.
        crate::api::botguests::revoke_owned_by(hub, person, "person").await;
        if let Some(bin) = bin
            && let Err(e) = locked_run(bin, &["handle", person, "kith", "--rm"]).await
        {
            tracing::warn!(error = format!("{e:#}"), person, "couldn't remove an invited account's handle");
        }
        return Ok(());
    };
    if let Some(bin) = bin
        && let Err(e) = locked_run(bin, &["handle", person, "kith", &still.user_id]).await
    {
        tracing::warn!(error = format!("{e:#}"), person, "couldn't keep an invited account's handle");
    }
    Ok(())
}

/// One person of `kith-auth people --json`, as far as a revoke goes.
#[derive(Deserialize, Debug)]
pub struct AuthPerson {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub owner: bool,
    #[serde(default)]
    pub bot_of: String,
    /// Their Kith account, the one name a person has on every Mac of the owner; empty for one known only here.
    #[serde(default)]
    pub kith: String,
    /// Their chat handles (`telegram` -> id) other than a Kith account.
    #[serde(default)]
    pub handles: std::collections::BTreeMap<String, String>,
    /// When they themselves were revoked (not merely the owner of a revoked bot's).
    #[serde(default)]
    pub revoked_at: Option<i64>,
    /// The agents they hold a membership row for, as the rows stand (a revoked person's too).
    #[serde(default)]
    pub agents: Vec<AuthAgent>,
}

/// One membership row of a person in `kith-auth people --json`: `via` is `own`, or `everyone` for the `*` row.
#[derive(Deserialize, Debug)]
pub struct AuthAgent {
    pub agent: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub via: String,
}

pub async fn auth_people(bin: &Path) -> Result<Vec<AuthPerson>> {
    let out = crate::api::authority::run_auth(bin, &["people", "--json"]).await?;
    serde_json::from_str(&out).context("reading kith-auth people --json")
}

/// [`auth_people`] as the owner's access stands now. With `KITH_CORE_AUTHORITY=1` the core holds the membership rows
/// (M2-17), so each person's `agents` come from
/// `people.list` and kith-auth only says who the people are. A core that can't be asked is an error, never a list that
/// reads as the old file.
pub async fn auth_people_now(bin: &Path) -> Result<Vec<AuthPerson>> {
    let mut people = auth_people(bin).await?;
    if crate::api::authority::guard_on_core() {
        // Marked while the host believes it is switched: the core refuses it once authority is back on auth.json, and
        // the list kith-auth gave above (the file's rows) then stands.
        let marked = json!({ "viaSwitch": crate::api::authority::switched() });
        let rows = match crate::api::authority::owner_call("people.list", marked, true).await {
            Ok(rows) => rows,
            Err(e)
                if e.downcast_ref::<crate::api::authority::CoreRefused>()
                    .is_some_and(|r| crate::api::authority::is_not_switched(&r.0)) =>
            {
                return Ok(people);
            }
            Err(e) => return Err(e),
        };
        let rows = rows["rows"].as_array().cloned().unwrap_or_default();
        let agent = |r: &serde_json::Value| AuthAgent {
            agent: r["agent"].as_str().unwrap_or_default().to_owned(),
            role: r["preset"].as_str().unwrap_or_default().to_owned(),
            via: r["via"].as_str().unwrap_or_default().to_owned(),
        };
        for p in &mut people {
            // The person's own rows, and the `*` row for everyone, as kith-auth lists them.
            p.agents =
                rows.iter().filter(|r| r["via"] == "everyone" || r["person"] == p.id.as_str()).map(agent).collect();
            // The `*` row first, so a person's own row for the same agent is the one the mirror keeps.
            p.agents.sort_by_key(|a| a.via != "everyone");
        }
    }
    Ok(people)
}

/// Makes the store's copy of each person's own agents (`PersonRow.agents`) what kith-auth says, so a membership added or
/// removed with `kith-auth member` shows in the one sync reader of it, `roles::event_for`. kith-auth wins: a person
/// kith-auth no longer lists holds nothing. A revoked person's copy is left as it stands (their rows stand for the
/// undo, and a revoke already cuts them off whatever the copy says). Only called with a list kith-auth really gave.
///
/// Returns the people whose copy it changed: the caller tells their open apps to read again (`people::resync_each`),
/// after it lets go of `AUTH_WRITES`. A write that failed is not returned, or every look would tell them again.
pub fn mirror_agents(store: &Store, auth: &[AuthPerson]) -> Vec<String> {
    let mut changed = Vec::new();
    let Ok(stored) = store.people() else { return changed };
    for row in stored {
        let want: std::collections::BTreeMap<String, String> = match auth.iter().find(|a| a.id == row.person_id) {
            Some(a) if a.revoked_at.is_some() => continue,
            // The `*` row too: `startChat` asks kith-auth, which honours it, so the one sync reader of this copy
            // (`roles::event_for`) must let a `*` agent's events through. kith-auth never lists a built-in agent in
            // `agents` (`agent_rows` skips them), and the `*` row never reaches a bot, so neither appears here.
            Some(a) => a.agents.iter().map(|r| (r.agent.clone(), r.role.clone())).collect(),
            None => std::collections::BTreeMap::new(),
        };
        if want == row.agents {
            continue;
        }
        match store.set_person_agents(&row.person_id, &want) {
            Ok(()) => changed.push(row.person_id),
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), person = row.person_id, "couldn't mirror kith-auth's agents");
            }
        }
    }
    changed
}

/// Reads kith-auth and mirrors it (see [`mirror_agents`]); a failed read changes nothing. Read and write happen under
/// `AUTH_WRITES`, as every other change of kith-auth's rows and this copy does: otherwise a `setPersonAccess` landing
/// between the read and the write would be overwritten by the older list. Then, with the lock let go, those whose copy
/// changed are told to read again.
pub async fn refresh_mirror(hub: &Hub) {
    let Some(bin) = account::bin().await else { return };
    let changed = {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        auth_people_now(&bin).await.map(|auth| mirror_agents(&hub.store, &auth)).unwrap_or_default()
    };
    crate::api::people::resync_each(hub, &changed).await;
}

/// How often the mirror is brought back in step with kith-auth, for a change made with the CLI. A member removed there
/// can hear events of their own chat, and keep it listed, for this long at most.
const MIRROR_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

pub fn start_mirror(hub: &std::sync::Arc<Hub>) {
    if cfg!(test) {
        return;
    }
    let hub = hub.clone();
    tokio::spawn(async move {
        loop {
            refresh_mirror(&hub).await;
            tokio::time::sleep(MIRROR_EVERY).await;
        }
    });
}

/// The kith-auth person `id`, or None when there is no such person.
pub async fn auth_person(bin: &Path, id: &str) -> Result<Option<AuthPerson>> {
    Ok(auth_people(bin).await?.into_iter().find(|p| p.id == id))
}

/// Applies the cloud's list of accounts this computer's owner revoked, on any of their Macs (R6): a person here whose
/// Kith account is listed gets the revoked state in kith-auth, and one revoked here whose account is no longer listed
/// gets it cleared (undone on another Mac), but only when `by.owner` is the one account whose pause of them stands here:
/// another owner's list, or none, says nothing of a pause it didn't make (`store::pause_makers`). A person with no Kith
/// account is this Mac's alone and is left as it is.
/// Runs before the memberships, so a membership the revoke cut finds its person already revoked (and keeps their handle
/// and bots for the undo). Returns the people newly revoked here, whose running turns the caller stops. None (a cloud
/// that predates revoking) changes nothing. An error fails the pull: this host stays out of sync rather than serve on
/// access it could not apply (I2). An undo clears a cut still owed of the person in the same locked section
/// (`core_revokes::clear_owed`).
pub async fn apply_revoked(hub: &Hub, bin: Option<&Path>, listed: Option<&[String]>, by: By<'_>) -> Result<Revoked> {
    apply_revoked_with(hub, bin, listed, by, by.held).await
}

/// Whose list a pull carries.
#[derive(Clone, Copy, Debug, Default)]
pub struct By<'a> {
    /// The account the cloud names as this Mac's owner.
    pub owner: Option<&'a str>,
    /// That account isn't the pinned owner (`remote::owner`): its pauses apply, its undos wait for the confirmation.
    pub held: bool,
}

/// [`apply_revoked`]; with `narrow_only` it only revokes and never un-revokes: while an owner change is held, and for a
/// pull whose forget of an earlier start failed (nobody is given back while someone of the old start may still be here).
async fn apply_revoked_with(
    hub: &Hub,
    bin: Option<&Path>,
    listed: Option<&[String]>,
    by: By<'_>,
    narrow_only: bool,
) -> Result<Revoked> {
    let (Some(bin), Some(listed)) = (bin, listed) else { return Ok(Revoked::default()) };
    // Before anyone is cut: a pause is never here without its maker.
    if let Some(owner) = by.owner {
        for account in listed {
            hub.store.pause_made(account, owner).context("couldn't keep who paused a person")?;
        }
    }
    let mut out = Revoked::default();
    let applied: Result<()> = async {
        for p in auth_people(bin).await?.into_iter().filter(|p| !p.kith.is_empty() && !p.owner && p.bot_of.is_empty()) {
            let revoked = listed.contains(&p.kith);
            if revoked == p.revoked_at.is_some() || (narrow_only && !revoked) {
                continue;
            }
            let flag = if revoked { "--revoke" } else { "--unrevoke" };
            // Each person is logged on their own (a pull can change several): a core that missed the change is said here,
            // once per person, because kith-auth exits 0 for it.
            let said = {
                let w = crate::api::people::AUTH_WRITES.lock().await;
                // The maker's row moves in the flip's own hold: an undo pressed here since the cloud was read has taken the
                // row written above, and a pause without one is never lifted by a later pull.
                match by.owner {
                    Some(owner) if revoked => {
                        hub.store.pause_made(&p.kith, owner).context("couldn't keep who paused a person")?;
                    }
                    _ if !revoked && !only_maker(&hub.store, &p.kith, by.owner)? => continue,
                    _ => {}
                }
                let said = crate::api::authority::run_auth_noted(bin, &["person", &p.id, flag, "--local"]).await;
                if said.is_ok() {
                    // A miss never stops the give-back below: the next pull takes the row (`forget_undone`).
                    if !revoked && let Err(e) = hub.store.pause_lifted(&w, &p.kith) {
                        tracing::warn!(error = format!("{e:#}"), person = p.id, "couldn't forget who paused a person");
                    }
                    // The set-aside or the give-back in the flip's own hold: a give-back landing after a re-revoke would
                    // hand a revoked person their devices back (architect's RevokePark model).
                    if revoked {
                        crate::remote::core_revokes::set_aside_held(hub, &p.id).await;
                    } else {
                        crate::remote::core_revokes::clear_owed(hub, &p.id).await;
                        crate::remote::core_revokes::restore_held(hub, &p.id).await;
                    }
                }
                said
            }
            .with_context(|| format!("kith-auth person {} {flag}", p.id))?
            .1;
            account::note_stderr(&p.id, &said);
            tracing::info!(person = p.id, revoked, "applied the owner's revoke from the cloud");
            if revoked { out.cut.push(p.id) } else { out.restored.push(p.id) }
        }
        Ok(())
    }
    .await;
    if let Err(e) = applied {
        // A later person failed: the ones revoked before it are cut off now, not left running until a later pull.
        for person in std::mem::take(&mut out.cut) {
            crate::api::people::cut_off_held(hub, &person).await;
        }
        return Err(e);
    }
    if let (Some(owner), false) = (by.owner, narrow_only) {
        forget_undone(hub, bin, owner, listed).await.context("couldn't forget who paused a person")?;
    }
    Ok(out)
}

/// Takes `owner`'s rows of the accounts it doesn't list: someone another account also paused, or who isn't paused or
/// isn't here. Read again under the lock: a pause pressed here since this pull read the cloud keeps its row.
pub(crate) async fn forget_undone(hub: &Hub, bin: &Path, owner: &str, listed: &[String]) -> Result<()> {
    if hub.store.pauses_undone(owner, listed)?.is_empty() {
        return Ok(());
    }
    let w = crate::api::people::AUTH_WRITES.lock().await;
    let people = auth_people(bin).await?;
    for account in hub.store.pauses_undone(owner, listed)? {
        let paused = people.iter().any(|p| p.kith == account && p.revoked_at.is_some());
        hub.store.pause_undone(&w, &account, owner, paused)?;
    }
    Ok(())
}

/// Whether `owner`'s is the one pause of `account` that stands here, so its undo gives them back.
fn only_maker(store: &Store, account: &str, owner: Option<&str>) -> Result<bool> {
    Ok(owner.is_some_and(|o| !o.is_empty()) && store.pause_makers(account)?.iter().map(String::as_str).eq(owner))
}

/// The accounts to hold revoked: what the cloud lists as revoked, plus every account whose contact with the owner has
/// ended. Today the two agree (an ended contact always has its revocation row, C-R); the union keeps this Mac right if a
/// contact ever ends another way (an account deleted). Only the owner's OWN contacts count (the owner invited the other
/// account): a contact the other person made with the owner is hers, and her ending it is not the owner revoking her
/// agents' access, which is what the union applies. A contact the cloud doesn't say it of (`mine` absent) is the
/// owner's, as before. `None` when the cloud lists no revoked accounts (one that predates revoking): nothing is changed
/// then.
pub fn effective_revoked(listed: Option<&[String]>, contacts: Option<&[HostContact]>) -> Option<Vec<String>> {
    let mut all = listed?.to_vec();
    for c in contacts.unwrap_or_default().iter().filter(|c| !c.live && c.mine.unwrap_or(true)) {
        if !all.contains(&c.user_id) {
            all.push(c.user_id.clone());
        }
    }
    Some(all)
}

/// What a pull applies of the owner's access before it lets the sync lease renew (§4.1): the contacts are mirrored, then
/// an ended contact is a revoke like one the cloud lists, and a binding made before the base of its live contact ends.
/// An error fails the whole pull, so this host stays out of sync rather than serve on a contact it could not apply.
/// `contacts` is `None` from a cloud that predates them: the revoke list alone applies, as it always did.
pub async fn apply_revoked_and_contacts(
    hub: &Hub,
    bin: Option<&Path>,
    listed: Option<&[String]>,
    contacts: Option<&[HostContact]>,
    by: By<'_>,
) -> Result<Revoked> {
    if let Some(contacts) = contacts {
        hub.store.put_contacts(contacts).context("couldn't keep the cloud's contacts")?;
    }
    // What the cloud lists as the owner's own revocations, kept so a share can refuse to grant under one (a person a fresh
    // start forgot has no row here to say it).
    if let Some(listed) = listed {
        hub.store
            .kv_set(CLOUD_REVOKED, &json!(listed).to_string())
            .context("couldn't keep the cloud's revoked list")?;
    }
    // C2: a fresh start of a contact brings nothing of the old one back. Whoever was made or bound before the live
    // contact's base is forgotten whole BEFORE anyone is un-revoked, or an un-revoke (and `end_access`, which keeps
    // lends) would bring every old lend back with the next share (model B7).
    let forgot = if contacts.is_some() { forget_earlier_starts(hub, bin).await } else { Ok(()) };
    let effective = effective_revoked(listed, contacts);
    if let Err(e) = forgot {
        // The revokes still land (they only narrow); nobody is un-revoked, and the pull fails so this Mac stays out of sync.
        let cut = apply_revoked_with(hub, bin, effective.as_deref(), by, true).await;
        for person in cut.map(|c| c.cut).unwrap_or_default() {
            crate::api::people::cut_off_held(hub, &person).await;
        }
        return Err(e);
    }
    let mut out = apply_revoked(hub, bin, effective.as_deref(), by).await?;
    if contacts.is_some() {
        end_below_base(hub, bin, &mut out).await?;
    }
    Ok(out)
}

/// kv: the accounts the cloud last listed as revoked by the owner.
const CLOUD_REVOKED: &str = "cloud.revoked";

/// The accounts the cloud last listed as revoked by the owner (a pause, or a remove the other side joined).
pub fn stored_revoked(store: &Store) -> Vec<String> {
    store.kv_get(CLOUD_REVOKED).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// Forgets every person of an earlier start of their account's contact, in one hold of `AUTH_WRITES` (the same locked
/// pull step as the un-revoke that follows). A failure fails the pull: this host stays out of sync rather than serve a
/// lend of an earlier start.
async fn forget_earlier_starts(hub: &Hub, bin: Option<&Path>) -> Result<()> {
    let (Some(bin), false) = (bin, hub.store.people_to_forget()?.is_empty()) else { return Ok(()) };
    let _w = crate::api::people::AUTH_WRITES.lock().await;
    super::forget::forget_stale_held(hub, bin).await
}

/// A binding made under an epoch before the base of its live contact is a lend of an earlier start: it ends as a gone
/// membership does. Unreachable while a contact only comes back by undo (which keeps the base), but it is the rule the
/// model checked.
async fn end_below_base(hub: &Hub, bin: Option<&Path>, out: &mut Revoked) -> Result<()> {
    for m in hub.store.memberships_below_base()? {
        tracing::info!(person = m.person_id, "a lend of an earlier start of the contact ends");
        hub.store.remove_membership(&m.membership_id)?;
        if let Err(e) = end_access(hub, bin, &m.person_id).await {
            // The ones revoked before this failure are cut off now, as `apply_revoked` does for a later person failing.
            for person in std::mem::take(&mut out.cut) {
                crate::api::people::cut_off_held(hub, &person).await;
            }
            return Err(e);
        }
    }
    Ok(())
}

/// The people [`apply_revoked`] changed here.
#[derive(Default)]
pub struct Revoked {
    /// Newly revoked: the caller cuts them off.
    pub cut: Vec<String>,
    /// Undone on another Mac: what the revoke kept was given back here, in the undo's own locked section.
    pub restored: Vec<String>,
}

/// Whether `person` is revoked here (their own state). False when kith-auth can't say: the caller then does what it
/// did before revoking existed.
async fn revoked_here(bin: &Path, person: &str) -> bool {
    auth_person(bin, person).await.ok().flatten().is_some_and(|p| p.revoked_at.is_some())
}

fn pending(store: &Store) -> Vec<String> {
    store.kv_get(PENDING_REVOKES).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// Changes the queue in one step: it is read again here, so a membership queued while a retry was awaiting the cloud
/// is kept, and no `.await` sits between the read and the write (same shape as cloud.rs `update_pending_revokes`).
fn update_pending(store: &Store, change: impl FnOnce(&mut Vec<String>)) {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one_at_a_time = WRITING.locked();
    let mut ids = pending(store);
    change(&mut ids);
    let saved =
        serde_json::to_string(&ids).map_err(anyhow::Error::from).and_then(|v| store.kv_set(PENDING_REVOKES, &v));
    if let Err(e) = saved {
        tracing::warn!(error = format!("{e:#}"), "couldn't remember a membership to revoke");
    }
}

/// Tells the cloud of memberships that ended here before a revoke kept them (earlier versions queued these); a failure
/// is retried on later pulls.
pub async fn retry_revokes(hub: &Hub) {
    let ids = pending(&hub.store);
    if ids.is_empty() {
        return;
    }
    let mut confirmed = vec![];
    for id in ids {
        match super::cloud::post(hub, &path::host_revoke_membership(&id), &json!({})).await {
            Ok(_) => confirmed.push(id),
            Err(e) if super::cloud::refused_with(&e, 404) => confirmed.push(id),
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), membership = id, "couldn't revoke a membership in the cloud");
            }
        }
    }
    // Only what the cloud confirmed leaves the queue: an id queued during the awaits above stays.
    update_pending(&hub.store, |ids| ids.retain(|i| !confirmed.contains(i)));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::remote::identity::Identity;
    use axum::response::IntoResponse;
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Default)]
    struct Gate {
        entered: Notify,
        release: Notify,
        first: std::sync::atomic::AtomicBool,
    }

    /// A cloud that holds its first revoke call until released and refuses every other.
    async fn gated_cloud(gate: Arc<Gate>) -> String {
        use axum::extract::State as Ax;
        use axum::http::StatusCode;
        use std::sync::atomic::Ordering;
        let app = axum::Router::new()
            .route(
                "/v1/host/memberships/{id}/revoke",
                axum::routing::post(|Ax(g): Ax<Arc<Gate>>| async move {
                    if g.first.swap(true, Ordering::SeqCst) {
                        return (StatusCode::INTERNAL_SERVER_ERROR, "no").into_response();
                    }
                    g.entered.notify_one();
                    g.release.notified().await;
                    axum::Json(json!({})).into_response()
                }),
            )
            .with_state(gate);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn a_membership_queued_during_a_retry_is_kept() {
        let dir = std::env::temp_dir().join(format!("kith-members-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let hub = Hub::new(store, "host".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);
        let gate = Arc::new(Gate::default());
        hub.store.kv_set("test_cloud_url", &gated_cloud(gate.clone()).await).unwrap();
        update_pending(&hub.store, |ids| ids.push("mem_a".into()));

        let retry = tokio::spawn({
            let hub = hub.clone();
            async move { retry_revokes(&hub).await }
        });
        gate.entered.notified().await;
        update_pending(&hub.store, |ids| ids.push("mem_b".into()));
        gate.release.notify_one();
        retry.await.unwrap();

        assert_eq!(pending(&hub.store), ["mem_b"], "the confirmed id is gone, the one queued meanwhile is not");
    }
}
