//! A guest's own account of a connector (docs/plans/guest-own-connectors.md sections 4 and 6; model `GuestAccounts.tla`).
//!
//! The owner of agent X turns on `members[X][P].own_accounts` ("may use their own accounts") for one share. While it is
//! on, person P can connect an account of their own (a profile of `<connector>/<account>` marked `by_person`, its `person`
//! P's canonical id) and put it on the row `grants[X@P][<connector>]`. Nothing here reads or keeps a token: the host holds
//! those (P4 deletes them); this is the rows that say who may use what.
//!
//! Every method is one step of the locked write, takes `canonical(person)` INSIDE that step and writes only under that id,
//! so a rename that commits before it is seen and one that commits after moves what it wrote (`person_rename` moves the
//! row, the `agent@person` key and the profile's `person` together). Nothing is keyed by an id as the caller gave it.
//! The host calls them as the owner (`viaSwitch`); a guest never reaches the core.
//!
//! The rule the model checks (G5): an `X@P` row of a person's own account exists only while the switch is on, X is shared
//! with P, P is not cut off, and the profile is P's. The writer that makes the row ([`own_use`]) and every writer that
//! takes the switch or the share away ([`switch_off`] through [`own_accounts_set`], an unshare, the owner removing the
//! row) are each one step, so no read of the switch can sit apart from the write it allows (`brk-split`). The owner
//! removing such a row turns the switch off in the same step, or the guest's next `own_use` would write it back
//! (`brk-owner-cut`, G8).

use kith_kernel::secrets::{self, Ctx};
use serde_json::{Value, json};

use super::secret_closing::{give_inc, inc_of, refuse_closing, rev_of, service_of};
use super::secret_writes::{grant_list, grant_value, is_label, peek, plain, top};
use super::write::{R, die, entry, is_bot, need_person, people, table, truthy, usage};

/// The accounts the host treats as the connector's own (`host`, and `default`, which `oauth.rs` `place_of` falls back to
/// the connector row's own tokens for): never a person's own account name.
pub(super) fn reserved(account: &str) -> bool {
    matches!(account, "host" | "default")
}

/// A profile a person connected themselves.
pub(super) fn is_by_person(auth: &Value, profile: &str) -> bool {
    peek(auth, "profiles")
        .and_then(|p| p.get(profile))
        .is_some_and(|p| truthy(p.get("by_person")))
}

/// The id the person is under now, after the checks every method makes: a person (not the owner, whose accounts are the
/// owner's own rows, and not a bot, which never uses a guest's accounts).
fn guest(auth: &Value, person: &str) -> R<String> {
    if !plain(person) {
        return usage("a name may not be empty or hold a control character");
    }
    let canon = secrets::canonical(auth, person);
    need_person(auth, &canon)?;
    if secrets::is_owner(auth, &canon) {
        return die(format!(
            "{canon} is the owner: their accounts are their own, no switch applies"
        ));
    }
    if is_bot(auth, &canon) {
        return die(format!(
            "{canon} is a bot: a bot never uses a guest's accounts"
        ));
    }
    Ok(canon)
}

fn share_row<'a>(auth: &'a Value, agent: &str, canon: &str) -> Option<&'a Value> {
    auth.get("members")
        .and_then(|m| m.get(agent))
        .and_then(|r| r.get(canon))
        .filter(|r| r.is_object())
}

fn switch_on(auth: &Value, agent: &str, canon: &str) -> bool {
    share_row(auth, agent, canon).is_some_and(|r| truthy(r.get("own_accounts")))
}

/// Takes every own-account profile (`by_person`) off the `agent@person` row, and the row with it when nothing else is on it.
/// Rows the owner wrote for that key (not marked) stay. Returns how many profiles went.
pub(super) fn drop_own_rows(auth: &mut Value, agent: &str, canon: &str) -> usize {
    let key = format!("{agent}@{canon}");
    let own: Vec<String> = peek(auth, "grants")
        .and_then(|g| g.get(&key))
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .flat_map(|(_, v)| grant_list(Some(v)))
        .filter(|p| is_by_person(auth, p))
        .collect();
    if own.is_empty() {
        return 0;
    }
    let Some(grants) = auth.get_mut("grants").and_then(Value::as_object_mut) else {
        return 0;
    };
    let mut gone = 0;
    if let Some(by_service) = grants.get_mut(&key).and_then(Value::as_object_mut) {
        for svc in by_service.keys().cloned().collect::<Vec<_>>() {
            let have = grant_list(by_service.get(&svc));
            let left: Vec<String> = have.iter().filter(|p| !own.contains(p)).cloned().collect();
            if left.len() == have.len() {
                continue;
            }
            gone += have.len() - left.len();
            if left.is_empty() {
                by_service.shift_remove(&svc);
            } else {
                by_service.insert(svc, grant_value(&left));
            }
        }
        if by_service.is_empty() {
            grants.shift_remove(&key);
        }
    }
    gone
}

/// The switch off, and every `agent@person` row of their own accounts with it. The share row stays as it is.
fn switch_off(auth: &mut Value, agent: &str, canon: &str) -> usize {
    if let Some(row) = auth
        .get_mut("members")
        .and_then(|m| m.get_mut(agent))
        .and_then(|r| r.get_mut(canon))
        .and_then(Value::as_object_mut)
    {
        row.remove("own_accounts");
    }
    drop_own_rows(auth, agent, canon)
}

/// After a rename merged two agents' rows: a row of someone's own accounts on `agent` stays only while the kept share row
/// has the switch on (G5). The merge keeps the new name's membership row whole, so a guest's own-account rows that came
/// from the old name's can sit beside a row with the switch off.
pub(super) fn settle_merged(auth: &mut Value, agent: &str) {
    let prefix = format!("{agent}@");
    let who: Vec<String> = peek(auth, "grants")
        .into_iter()
        .flatten()
        .filter_map(|(k, _)| k.strip_prefix(&prefix).map(str::to_owned))
        .collect();
    for w in who {
        if !switch_on(auth, agent, &w) {
            drop_own_rows(auth, agent, &w);
        }
    }
}

/// An unshare: X is no longer shared with P, so no row of P's own accounts stays on X. Called with the id as the caller
/// named it; a person who went by another id has their rows under the one they have now.
pub(super) fn unshare(auth: &mut Value, agent: &str, pid: &str) {
    let canon = secrets::canonical(auth, pid);
    drop_own_rows(auth, agent, &canon);
    if canon != pid {
        drop_own_rows(auth, agent, pid);
    }
}

/// G8: the owner took the `key` (`agent@person`) row's `removed` profiles away by a path of their own. If one was a guest's
/// own account, the switch goes off in the same step, so the guest cannot write the row back.
pub(super) fn owner_cut(auth: &mut Value, key: &str, removed: &[String]) {
    let Some((agent, who)) = key.rsplit_once('@') else {
        return;
    };
    if !removed.iter().any(|p| is_by_person(auth, p)) {
        return;
    }
    let canon = secrets::canonical(auth, who);
    switch_off(auth, agent, &canon);
}

/// The owner's switch: `members[agent][person].own_accounts`, on or off. Off also deletes every `agent@person` row of
/// their own accounts, in this step; on again does not bring them back (the person turns Use on again).
pub(crate) fn own_accounts_set(
    auth: &mut Value,
    c: &Ctx,
    agent: &str,
    person: &str,
    on: bool,
) -> R<Value> {
    super::secret_writes::owner_only(c, auth)?;
    if !plain(agent) {
        return usage("a name may not be empty or hold a control character");
    }
    // Off only takes access away, so it answers ok for a person who is unshared or gone (nothing is left to delete then).
    if !on {
        let canon = secrets::canonical(auth, person);
        let dropped = switch_off(auth, agent, &canon);
        return Ok(
            json!({ "ok": true, "person": canon, "ownAccounts": false, "dropped": dropped }),
        );
    }
    let canon = guest(auth, person)?;
    if share_row(auth, agent, &canon).is_none() {
        return die(format!("{agent} is not shared with {canon}"));
    }
    entry(entry(table(auth, "members"), agent), &canon)
        .insert("own_accounts".to_owned(), Value::Bool(true));
    Ok(json!({ "ok": true, "person": canon, "ownAccounts": true, "dropped": 0 }))
}

/// A person's profile of a connector, made by them. Refused for a person who is cut off or unknown, and, when the caller
/// names the `start` (the person's first id, which a re-added person never has again: ids are not reused), for one who is
/// not in that start any more. A sign-in that began before a removal and finished after it lands nowhere.
pub(crate) fn own_profile_create(
    auth: &mut Value,
    c: &Ctx,
    person: &str,
    profile: &str,
    start: &str,
    inc: Option<&str>,
) -> R<Value> {
    super::secret_writes::owner_only(c, auth)?;
    let Some((svc, account)) = profile.split_once('/') else {
        return usage("an account is named <service>/<account>, e.g. googledrive/g-1a2b");
    };
    if !is_label(svc) || !is_label(account) || reserved(account) {
        return usage("an account is named <service>/<account>, e.g. googledrive/g-1a2b");
    }
    let canon = guest(auth, person)?;
    if secrets::cut_off(auth, &canon) {
        return die(format!(
            "{canon} is revoked or suspended: no account is made for them"
        ));
    }
    // `start` is required: a finish without it would be unfenced. It is the first id the person went by, a start marker
    // only because an id is never reused: a removed person's id is retired and a new person gets another. The one way an
    // id comes free is `person --rm --unused` (revoke.rs `person_remove_unused`), which refuses anything the person has
    // and is reachable only before an invite link went out, so no sign-in can have begun under it.
    if secrets::first_id(auth, &canon) != start {
        return die(format!(
            "{person} is not in the start this sign-in began in (removed and added again since)"
        ));
    }
    refuse_closing(auth, profile)?;
    let exists = peek(auth, "profiles").is_some_and(|p| p.contains_key(profile));
    if exists {
        // the same call again (a retry after a lost answer) answers the same; anyone else's profile is not touched
        let mine = is_by_person(auth, profile)
            && peek(auth, "profiles")
                .and_then(|p| p.get(profile))
                .and_then(|p| p.get("person"))
                .and_then(Value::as_str)
                == Some(canon.as_str());
        if !mine {
            return die(format!("{profile} exists already"));
        }
        return Ok(
            json!({ "ok": true, "profile": profile, "person": canon, "inc": inc_of(auth, profile) }),
        );
    }
    super::secret_closing::check_inc(auth, profile, inc)?;
    let prof = entry(top(auth, "profiles"), profile);
    prof.insert("person".to_owned(), Value::String(canon.clone()));
    prof.insert("by_person".to_owned(), Value::Bool(true));
    give_inc(auth, profile, inc);
    Ok(json!({ "ok": true, "profile": profile, "person": canon, "inc": inc_of(auth, profile) }))
}

/// `myAccountUse`: writes `grants[agent@person][<connector>] = profile`, re-reading in this step that the agent is shared
/// with the person, the switch is on, the person is not cut off, and the profile is theirs. Asking again changes nothing.
/// `if_rev` is the revision of the row the caller read (the row's rev-CAS, as `people.secretGrant` has it).
pub(crate) fn own_use(
    auth: &mut Value,
    c: &Ctx,
    agent: &str,
    person: &str,
    profile: &str,
    if_rev: Option<u64>,
) -> R<Value> {
    super::secret_writes::owner_only(c, auth)?;
    if !plain(agent) || !plain(profile) || !profile.contains('/') {
        return usage("an account is named <service>/<account>, e.g. googledrive/g-1a2b");
    }
    if reserved(profile.split_once('/').map_or("", |(_, a)| a)) {
        return die(format!(
            "{profile} is the connector's own account, never a person's"
        ));
    }
    let canon = guest(auth, person)?;
    if secrets::cut_off(auth, &canon) {
        return die(format!(
            "{canon} is revoked or suspended: nothing is granted to {agent}@{canon}"
        ));
    }
    if share_row(auth, agent, &canon).is_none() {
        return die(format!("{agent} is not shared with {canon}"));
    }
    if !switch_on(auth, agent, &canon) {
        return die(format!(
            "the owner has not allowed {canon} to use their own accounts on {agent}"
        ));
    }
    let theirs = is_by_person(auth, profile)
        && peek(auth, "profiles")
            .and_then(|p| p.get(profile))
            .and_then(|p| p.get("person"))
            .and_then(Value::as_str)
            == Some(canon.as_str());
    if !theirs {
        return die(format!("{profile} is not an account {canon} connected"));
    }
    refuse_closing(auth, profile)?;
    let (key, svc) = (format!("{agent}@{canon}"), service_of(profile).to_owned());
    if if_rev.is_some_and(|r| rev_of(auth, &key, &svc) != r) {
        return die(format!(
            "{key}'s {svc} grant changed while this ran; look again and retry"
        ));
    }
    // a row the owner wrote there is the owner's to change, not the person's
    let now = peek(auth, "grants")
        .and_then(|g| g.get(&key))
        .and_then(|g| g.get(&svc));
    if grant_list(now).iter().any(|p| !is_by_person(auth, p)) {
        return die(format!(
            "{key} has a {svc} grant the owner made; it is the owner's to change"
        ));
    }
    entry(top(auth, "grants"), &key).insert(svc, grant_value(&[profile.to_owned()]));
    Ok(json!({ "ok": true, "person": canon }))
}

/// The person's own undo of [`own_use`]: their `agent@person` row of the connector goes, an owner's row of the same key
/// stays. Nothing is refused for a person who is cut off or gone: it only takes access away.
pub(crate) fn own_unuse(
    auth: &mut Value,
    c: &Ctx,
    agent: &str,
    person: &str,
    service: &str,
) -> R<Value> {
    super::secret_writes::owner_only(c, auth)?;
    if !plain(agent) || !plain(service) {
        return usage("a name may not be empty or hold a control character");
    }
    let canon = secrets::canonical(auth, person);
    let key = format!("{agent}@{canon}");
    let own: Vec<String> = peek(auth, "grants")
        .and_then(|g| g.get(&key))
        .and_then(|g| g.get(service))
        .map(|v| grant_list(Some(v)))
        .unwrap_or_default()
        .into_iter()
        .filter(|p| is_by_person(auth, p))
        .collect();
    if let Some(grants) = auth.get_mut("grants").and_then(Value::as_object_mut)
        && let Some(by_service) = grants.get_mut(&key).and_then(Value::as_object_mut)
    {
        let left: Vec<String> = grant_list(by_service.get(service))
            .into_iter()
            .filter(|p| !own.contains(p))
            .collect();
        if left.is_empty() {
            by_service.shift_remove(service);
        } else {
            by_service.insert(service.to_owned(), grant_value(&left));
        }
        if by_service.is_empty() {
            grants.shift_remove(&key);
        }
    }
    Ok(json!({ "ok": true, "removed": own.len() }))
}

/// The person's Disconnect: the account is marked closing (so nothing is granted on it any more) and every row naming it
/// goes, in this step. The caller deletes the token, then `people.secretDrop` ends it (P4); asking again answers the same.
pub(crate) fn own_disconnect(auth: &mut Value, c: &Ctx, person: &str, profile: &str) -> R<Value> {
    super::secret_writes::owner_only(c, auth)?;
    if !plain(profile) || !profile.contains('/') {
        return usage("an account is named <service>/<account>, e.g. googledrive/g-1a2b");
    }
    let canon = secrets::canonical(auth, person);
    let mine = is_by_person(auth, profile)
        && peek(auth, "profiles")
            .and_then(|p| p.get(profile))
            .and_then(|p| p.get("person"))
            .and_then(Value::as_str)
            == Some(canon.as_str());
    if !mine {
        return die(format!("{profile} is not an account {canon} connected"));
    }
    let inc = inc_of(auth, profile);
    top(auth, "closing_profiles").insert(profile.to_owned(), Value::String(inc.clone()));
    super::secret_closing::drop_grants_where(auth, service_of(profile), |p| p == profile);
    Ok(json!({ "ok": true, "inc": inc }))
}

/// Whether the owner's own `secret_grant` of `profile` onto `key` (`agent@person`) may land: a person's own account goes
/// only onto that person's row (never an agent's own, G6), and only while the switch is on (G5).
pub(super) fn check_owner_grant(auth: &Value, key: &str, profile: &str) -> R<()> {
    if !is_by_person(auth, profile) {
        return Ok(());
    }
    if reserved(profile.split_once('/').map_or("", |(_, a)| a)) {
        return die(format!(
            "{profile} is the connector's own account, never a person's"
        ));
    }
    let owner_of = peek(auth, "profiles")
        .and_then(|p| p.get(profile))
        .and_then(|p| p.get("person"))
        .and_then(Value::as_str);
    let Some((agent, who)) = key.rsplit_once('@') else {
        return die(format!(
            "{profile} is a person's own account: it goes only onto their own row"
        ));
    };
    let canon = secrets::canonical(auth, who);
    if owner_of != Some(canon.as_str()) {
        return die(format!("{profile} is another person's own account"));
    }
    if !people(auth).contains_key(&canon) || !switch_on(auth, agent, &canon) {
        return die(format!(
            "the owner has not allowed {canon} to use their own accounts on {agent}"
        ));
    }
    Ok(())
}

/// An owner command that would move, share, re-point or grant a person's own account somewhere `check_owner_grant` would
/// refuse it (an agent's own row, another person, a shared lend) is refused: a person's own account stays that person's.
pub(super) fn refuse_own(auth: &Value, profile: &str, what: &str) -> R<()> {
    if is_by_person(auth, profile) {
        return die(format!(
            "{profile} is a person's own account: it is not {what} by the owner"
        ));
    }
    Ok(())
}

/// The owner closes `profile` (`secretClose`): if it is a person's own account, the switches of that person's shares go
/// off in the same write, or their next `own_use` would find a closed account refused and the rest still allowed.
pub(super) fn closed(auth: &mut Value, profile: &str) {
    if !is_by_person(auth, profile) {
        return;
    }
    let Some(person) = peek(auth, "profiles")
        .and_then(|p| p.get(profile))
        .and_then(|p| p.get("person"))
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return;
    };
    let canon = secrets::canonical(auth, &person);
    let agents: Vec<String> = auth
        .get("members")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, rows)| rows.get(&canon).is_some())
        .map(|(a, _)| a.clone())
        .collect();
    for agent in agents {
        switch_off(auth, &agent, &canon);
    }
}

/// A removed person's own accounts are marked closing, in the removal's write, so their tokens are deleted whatever order
/// the host and the core finish in (P4).
pub(super) fn close_all_of(auth: &mut Value, ids: &[String]) {
    let own: Vec<String> = peek(auth, "profiles")
        .into_iter()
        .flatten()
        .filter(|(_, p)| {
            truthy(p.get("by_person"))
                && p.get("person")
                    .and_then(Value::as_str)
                    .is_some_and(|x| ids.iter().any(|i| i == x))
        })
        .map(|(n, _)| n.clone())
        .collect();
    for p in own {
        let inc = inc_of(auth, &p);
        top(auth, "closing_profiles").insert(p, Value::String(inc));
    }
}
