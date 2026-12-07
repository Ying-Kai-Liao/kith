//! Connector accounts in the core (plan section 7, O2a): the three rules the `AccountGrants` model needs the core to hold.
//!
//! - **R-rev**: a grant row has a revision (`grant_revs`) that every write to it bumps (`store.rs` does the bump, from the
//!   difference between the tables before and after, so no writer can forget it). A caller that read the row sends
//!   `ifRev`; a row that moved since is refused. A row nobody has written reads as revision 0.
//! - **R-live**: a delete first marks the account (`closing_profiles`, tied to the incarnation marked) or the whole
//!   connector (`closing_services`) and drops the grants in the SAME step ([`secret_close`]). A grant, a re-point or a set
//!   refuses while a mark holds (`refuse_closing`). Each later step ([`secret_drop`]) acts only while its mark, and the
//!   incarnation it was placed on, still holds. A dropped profile takes its mark with it, so a re-made account is a new
//!   incarnation with no mark and no grants. A connector's mark stays until [`secret_reopen`], which refuses while any of
//!   its accounts is left.
//! - **R-incRefs**: a profile has an incarnation (`profile_incs`), opaque, new on each create. A profile made before them
//!   reads as `0`. The view gives it so a reader can use values of that incarnation only.
//!
//! None of this holds a value: the Keychain (or the host's vault) has them, and the caller deletes those between
//! [`secret_close`] and [`secret_drop`], values before refs.

use kith_kernel::secrets::Ctx;
use serde_json::{Map, Value, json};

use super::revoke::Life;
use super::secret_writes::{grant_list, grant_value, need_service, owner_only, peek, plain, top};
use super::write::{R, die, usage};

/// The incarnation of a profile that has none (every one made before incarnations).
const OLD_INC: &str = "0";

/// What a delete marks or drops.
#[derive(Clone, Copy)]
pub(crate) enum Target<'a> {
    /// One account, `<service>/<account>`.
    Account(&'a str),
    /// A whole connector: every `<service>/*` account and every grant on it.
    Service(&'a str),
}

pub(super) fn service_of(profile: &str) -> &str {
    profile.split_once('/').map_or(profile, |(s, _)| s)
}

/// The incarnation of a profile that exists (`0` when it was made before incarnations).
pub(super) fn inc_of(auth: &Value, profile: &str) -> String {
    peek(auth, "profile_incs")
        .and_then(|m| m.get(profile))
        .and_then(Value::as_str)
        .unwrap_or(OLD_INC)
        .to_owned()
}

/// The revision of a grant row: 0 until something wrote it.
pub(super) fn rev_of(auth: &Value, agent: &str, service: &str) -> u64 {
    peek(auth, "grant_revs")
        .and_then(|m| m.get(agent))
        .and_then(|m| m.get(service))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

fn profile_exists(auth: &Value, profile: &str) -> bool {
    peek(auth, "profiles").is_some_and(|p| p.contains_key(profile))
}

fn service_closing(auth: &Value, svc: &str) -> bool {
    peek(auth, "closing_services").is_some_and(|m| m.contains_key(svc))
}

/// The mark on a profile: the incarnation it was placed on.
fn mark_of<'a>(auth: &'a Value, profile: &str) -> Option<&'a str> {
    peek(auth, "closing_profiles")
        .and_then(|m| m.get(profile))
        .and_then(Value::as_str)
}

/// A grant, a re-point, a set or a new profile is refused while its account or its connector is being deleted.
pub(super) fn refuse_closing(auth: &Value, profile: &str) -> R<()> {
    let svc = service_of(profile);
    if service_closing(auth, svc) {
        return die(format!(
            "{svc} is being removed: nothing is granted or added to it (try again once it is gone)"
        ));
    }
    if mark_of(auth, profile).is_some() {
        return die(format!(
            "{profile} is being deleted: nothing is granted or set on it (try again once it is gone)"
        ));
    }
    Ok(())
}

/// A new incarnation: `c<N>` from a counter that only goes up, so none repeats, and none looks like one a caller picked
/// (those are hex). The counter is stored with the write that uses it.
pub(super) fn mint_inc(auth: &mut Value) -> String {
    let n = auth
        .get("inc_next")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1);
    auth["inc_next"] = json!(n + 1);
    format!("c{n}")
}

/// A new profile's incarnation: the one the caller picked (after `check_inc`), else a minted one.
pub(super) fn give_inc(auth: &mut Value, profile: &str, wanted: Option<&str>) {
    let inc = wanted.map_or_else(|| mint_inc(auth), str::to_owned);
    top(auth, "profile_incs").insert(profile.to_owned(), Value::String(inc));
}

/// A caller's incarnation is 8 to 64 lowercase hex digits: opaque to the core, and never one the core mints.
pub(super) fn well_formed(inc: &str) -> bool {
    (8..=64).contains(&inc.len()) && inc.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

/// `set` and `grant` name an incarnation they wrote values for: the profile must still be that one. A profile that does
/// not exist yet takes it (or, with none named, gets a minted one).
pub(super) fn check_inc(auth: &Value, profile: &str, inc: Option<&str>) -> R<()> {
    let Some(want) = inc else { return Ok(()) };
    if profile_exists(auth, profile) {
        if inc_of(auth, profile) != want {
            return die(format!(
                "{profile} was re-made since these values were written for it; nothing recorded"
            ));
        }
    } else if !well_formed(want) {
        return usage("an incarnation is 8 to 64 lowercase hex digits");
    }
    Ok(())
}

/// Removes `profile` from every grant it is in (all agents, one service), by the way `revoke --profile` does one.
pub(super) fn drop_grants_where(auth: &mut Value, svc: &str, gone: impl Fn(&str) -> bool) {
    let Some(grants) = auth.get_mut("grants").and_then(Value::as_object_mut) else {
        return;
    };
    let mut emptied = Vec::new();
    for (agent, by_service) in grants.iter_mut() {
        let Some(by_service) = by_service.as_object_mut() else {
            continue;
        };
        let have = grant_list(by_service.get(svc));
        let left: Vec<String> = have.iter().filter(|p| !gone(p)).cloned().collect();
        if left.len() == have.len() {
            continue;
        }
        if left.is_empty() {
            by_service.shift_remove(svc);
        } else {
            by_service.insert(svc.to_owned(), grant_value(&left));
        }
        if by_service.is_empty() {
            emptied.push(agent.clone());
        }
    }
    for agent in emptied {
        grants.shift_remove(&agent);
    }
}

fn named(target: Target<'_>) -> R<&str> {
    let (Target::Account(n) | Target::Service(n)) = target;
    if !plain(n) {
        return usage("a name may not be empty or hold a control character");
    }
    match target {
        Target::Account(p) if !p.contains('/') => {
            usage("an account is named <service>/<account>, e.g. github/work")
        }
        Target::Service(s) if s.contains('/') => usage("a connector is named by its service, no /"),
        _ => Ok(n),
    }
}

/// Step one of a delete (model: `DStart`, `R1`): mark, and drop every grant naming it, in this one step. Asking again
/// for what is already marked changes nothing and answers the same, so a delete that crashed resumes here. An account
/// that is not there is refused (`no profile`): a retry after the drop finished reads that as done.
///
/// A connector's close may carry `expect`, the accounts (profile -> incarnation) the caller looked at: a connector that was
/// removed and reinstalled since has other ones, and a replayed close of the old removal is refused instead of dropping the
/// new connector's grants.
pub(crate) fn secret_close(
    auth: &mut Value,
    c: &Ctx,
    target: Target<'_>,
    expect: Option<&Map<String, Value>>,
) -> R<Value> {
    owner_only(c, auth)?;
    let name = named(target)?;
    match target {
        Target::Account(p) => {
            if !profile_exists(auth, p) {
                return die(format!("no profile '{p}'"));
            }
            let inc = inc_of(auth, p);
            top(auth, "closing_profiles").insert(p.to_owned(), Value::String(inc.clone()));
            super::own_accounts::closed(auth, p);
            drop_grants_where(auth, service_of(p), |g| g == p);
            Ok(json!({ "ok": true, "inc": inc }))
        }
        Target::Service(s) => {
            let accounts: Vec<String> = peek(auth, "profiles")
                .into_iter()
                .flat_map(Map::keys)
                .filter(|p| service_of(p) == s && p.contains('/'))
                .cloned()
                .collect();
            if let Some(want) = expect {
                let now: Map<String, Value> = accounts
                    .iter()
                    .map(|p| (p.clone(), Value::String(inc_of(auth, p))))
                    .collect();
                if &now != want {
                    return die(format!(
                        "{s} changed since you looked (its accounts are not the ones named); nothing was marked"
                    ));
                }
            }
            top(auth, "closing_services").insert(name.to_owned(), Value::Bool(true));
            let mut marked = Vec::new();
            for p in accounts {
                let inc = inc_of(auth, &p);
                top(auth, "closing_profiles").insert(p.clone(), Value::String(inc.clone()));
                marked.push(json!({ "profile": p, "inc": inc }));
            }
            for m in &marked {
                if let Some(p) = m.get("profile").and_then(Value::as_str) {
                    super::own_accounts::closed(auth, p);
                }
            }
            drop_grants_where(auth, s, |_| true);
            Ok(json!({ "ok": true, "accounts": marked }))
        }
    }
}

/// The later step of a delete (model: `DStep`, `R2`): removes the account's refs (or every account of the connector),
/// only while the mark holds, and for an account only while it is still the incarnation marked (`inc`, when the caller
/// names the one it closed). The mark of an account goes with it. Grants naming it are dropped again, in this step.
pub(crate) fn secret_drop(
    auth: &mut Value,
    c: &Ctx,
    target: Target<'_>,
    inc: Option<&str>,
) -> R<Value> {
    owner_only(c, auth)?;
    named(target)?;
    match target {
        Target::Account(p) => {
            let Some(marked) = mark_of(auth, p).map(str::to_owned) else {
                return die(format!(
                    "{p} is not being deleted (its mark is gone); nothing was dropped"
                ));
            };
            if inc.is_some_and(|i| i != marked)
                || (profile_exists(auth, p) && inc_of(auth, p) != marked)
            {
                return die(format!(
                    "{p} was re-made since it was marked; nothing was dropped"
                ));
            }
            drop_grants_where(auth, service_of(p), |g| g == p);
            top(auth, "profiles").shift_remove(p);
            top(auth, "profile_incs").shift_remove(p);
            top(auth, "closing_profiles").shift_remove(p);
            top(auth, "retired_profiles").shift_remove(p);
        }
        Target::Service(s) => {
            if !service_closing(auth, s) {
                return die(format!(
                    "{s} is not being removed (its mark is gone); nothing was dropped"
                ));
            }
            let accounts: Vec<String> = peek(auth, "profiles")
                .into_iter()
                .flat_map(Map::keys)
                .filter(|p| service_of(p) == s && p.contains('/'))
                .cloned()
                .collect();
            // every account was marked with the connector and none can be added since; one with no mark is not ours to drop
            if let Some(p) = accounts.iter().find(|p| mark_of(auth, p).is_none()) {
                return die(format!("{p} is not marked closing; nothing was dropped"));
            }
            drop_grants_where(auth, s, |_| true);
            for p in &accounts {
                top(auth, "profiles").shift_remove(p);
                top(auth, "profile_incs").shift_remove(p);
                top(auth, "closing_profiles").shift_remove(p);
            }
            top(auth, "retired_profiles").shift_remove(&format!("{s}/host"));
        }
    }
    Ok(json!({ "ok": true }))
}

/// The account a retired host profile's grants went to (`secret_repoint`), if `profile` is retired.
pub(super) fn retired_to<'a>(auth: &'a Value, profile: &str) -> Option<&'a str> {
    peek(auth, "retired_profiles")
        .and_then(|m| m.get(profile))
        .and_then(Value::as_str)
}

/// The connector migration's step (O5, model: M3s with M2c): every grant row naming `<service>/host` names
/// `<service>/default` instead, and the host profile is retired, in this one step.
///
/// - It reaches every row: an agent's, an `agent@person` row of a person who is revoked or suspended too, and a retired
///   agent's. It adds no row and gives no one anything the row did not already say (the account holds the same values), so
///   a person who is cut stays cut: `resolve` and `access::decide` check the cut when they read. An undo then restores
///   rows that work.
/// - Each row it changes moves its revision (the store bumps it), so a `connect` that read the row before is refused.
/// - Refused while the connector or `to` is being deleted, and when `to` is missing or is not the incarnation `to_inc` (the
///   one the caller copied the values to): a re-made account holds none of them.
/// - Retiring keeps the host profile's refs and what it grants readable and refuses no read. From then on a grant that
///   names it is written as `to` (`secret_grant`).
/// - Asking again is a no-op that answers the same, so a driver that crashed resumes here. A host profile retired to
///   another account is refused.
pub(crate) fn secret_repoint(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    service: &str,
    from: &str,
    to: &str,
    to_inc: &str,
) -> R<Value> {
    owner_only(c, auth)?;
    named(Target::Service(service))?;
    if !plain(from) || !plain(to) || !plain(to_inc) {
        return usage("a name may not be empty or hold a control character");
    }
    if from != format!("{service}/host") || !to.starts_with(&format!("{service}/")) || from == to {
        return usage(format!(
            "a re-point moves {service}/host to another {service}/<account>"
        ));
    }
    super::own_accounts::refuse_own(auth, to, "re-pointed to")?;
    refuse_closing(auth, to)?;
    refuse_closing(auth, from)?;
    if !profile_exists(auth, to) {
        return die(format!("no profile '{to}'"));
    }
    if inc_of(auth, to) != to_inc {
        return die(format!(
            "{to} was re-made since its values were written; nothing was re-pointed"
        ));
    }
    // A `connect --profile <id>/default` that ran before the migration can have made `to` empty (a grant makes a missing
    // profile): its refs must cover every name the connector declares or will migrate, or the grants would name an account
    // with missing values (model: A3Vals).
    let (_, spec) = need_service(c, life, service, None)?;
    let names = |key: &str| {
        spec.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<String>>()
    };
    let refs = peek(auth, "profiles").and_then(|p| p.get(to));
    if names("secrets")
        .into_iter()
        .chain(names("migrating"))
        .any(|n| refs.is_none_or(|r| r.get(&n).is_none()))
    {
        return die(format!(
            "{to} does not hold every key of {service} yet; nothing was re-pointed"
        ));
    }
    if let Some(other) = retired_to(auth, from).filter(|t| *t != to) {
        return die(format!("{from} was retired to {other}, not {to}"));
    }
    let mut moved = 0_u64;
    if let Some(grants) = auth.get_mut("grants").and_then(Value::as_object_mut) {
        for by_service in grants.values_mut().filter_map(Value::as_object_mut) {
            let have = grant_list(by_service.get(service));
            if !have.iter().any(|p| p == from) {
                continue;
            }
            // `to` takes the place of `from`; a row that has `to` already keeps the one
            let mut now: Vec<String> = Vec::with_capacity(have.len());
            for p in have {
                let p = if p == from { to.to_owned() } else { p };
                if !now.contains(&p) {
                    now.push(p);
                }
            }
            by_service.insert(service.to_owned(), grant_value(&now));
            moved += 1;
        }
    }
    top(auth, "retired_profiles").insert(from.to_owned(), Value::String(to.to_owned()));
    Ok(json!({ "ok": true, "moved": moved }))
}

/// Ends a connector's mark once its accounts are gone (model: the reinstall). Refused while one is left, so the order
/// mark, drop, finish cannot be skipped. Asking when no mark is there changes nothing.
pub(crate) fn secret_reopen(auth: &mut Value, c: &Ctx, service: &str) -> R<Value> {
    owner_only(c, auth)?;
    named(Target::Service(service))?;
    if let Some(p) = peek(auth, "profiles")
        .into_iter()
        .flat_map(Map::keys)
        .find(|p| service_of(p) == service && p.contains('/'))
        && service_closing(auth, service)
    {
        return die(format!(
            "{p} is still there: drop the accounts of {service} before reopening it"
        ));
    }
    if service_closing(auth, service) {
        top(auth, "closing_services").shift_remove(service);
    }
    Ok(json!({ "ok": true }))
}
