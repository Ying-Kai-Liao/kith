//! The secret writers `kith-auth` routes here on the authority tombstone (S-b): `set` (and `set --stdin-json [--grant]`),
//! `grant`, `revoke` / `disconnect`, and the `env` writer. Each is a port of its verb over the profiles, grants and env
//! tables, in the ONE locked step that writes, so the checks and the write see the same tables.
//!
//! The core never sees a value. `kith-auth` writes the Keychain item first (and reads it back), then tells the core the
//! NAMES of the variables it stored; the core records the reference `keychain:kith/<profile>#VAR` for each. A crash
//! between the two leaves an orphan Keychain item (or a rotated value under the same reference), never a grant without
//! its item. A key set after the step is never written as a `keychain:` envelope record either: the rollback keeps a
//! Keychain value that differs from the sealed one, so what the Keychain holds survives as it stands.
//!
//! The rules ported: a profile is `<service>/<account>`; a variable name matches the pattern and is one the service
//! declares; an `agent@person` grant needs that person now (checked in this step, so a grant can not land for an id that
//! was just removed); a grant's profiles start with `<service>/`; a host connector's `<id>/host` profile is marked
//! `{"store": "host"}`; a NEW profile's owner is stored as `kith-auth`'s `owner_of` answers it (the owner's id for a
//! personal service, NULL for a shared one), while an existing profile keeps its `person`, `*` and `with` as they are.
//! There is no lent check at write time: `granted()` checks at use, and the secrets view keeps that. One thing the file
//! never had: a caller whose environment names a non-owner `KITH_PERSON` is refused (the file's permissions stood in).

use kith_kernel::secrets::{self, Ctx, Die, Found, Rules};
use serde_json::{Map, Value, json};

use super::revoke::Life;
use super::secret_closing::{check_inc, give_inc, inc_of, refuse_closing, retired_to, rev_of};
use super::write::{self, R, die, entry, need_person, truthy, usage};

/// The keys of a profile that are not variables.
const PROFILE_KEYS: [&str; 4] = ["person", "with", "browser", "by_person"];

/// `HOST_STORE`: the mark of a host connector's profile, whose secrets (if any) the host keeps.
fn host_mark() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("store".to_owned(), json!("host"));
    m
}

/// A profile `disconnect` may remove: only the host-store mark (`HOST_STORE`), no variable of its own, nothing lent, no
/// browser. Its `person` is ignored: the core fills it for a personal service, the file never had it. A keyed profile
/// is the owner's to keep, so this is the only kind a write ever drops.
pub(super) fn is_host_store(p: &Value) -> bool {
    p.as_object().is_some_and(|o| {
        o.get("store") == Some(&json!("host"))
            && o.keys().all(|k| k == "store" || k == "person")
            && !o.contains_key("browser")
    })
}

/// `OP_REF_RE` of the resolvers, strictly: `op://<vault>/<item>/<field>` (a section may sit between), no whitespace or
/// control character, at most 512 bytes.
fn is_op_ref(r: &str) -> bool {
    r.len() <= 512
        && r.strip_prefix("op://").is_some_and(|rest| {
            let parts: Vec<&str> = rest.split('/').collect();
            (3..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty())
        })
        && !r.chars().any(|c| c.is_control() || c.is_whitespace())
        && !r.contains('?')
}

pub(super) fn plain(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_control)
}

/// `^[a-z0-9][a-z0-9._-]{0,39}$`: `SERVICE_RE` and `ACCOUNT_RE` are the same.
pub(super) fn is_label(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.len() <= 40
        && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

/// `VAR_RE`: `^[A-Za-z_][A-Za-z0-9_]{0,63}$`.
fn is_var(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && s.len() <= 64
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `AGENT_RE`: `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`.
fn is_agent(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.len() <= 64
        && cs.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A top-level table of auth.json (`profiles`, `grants`, `env`): `load_auth` makes them, and the view leaves them out
/// when empty.
pub(super) fn top<'a>(auth: &'a mut Value, name: &str) -> &'a mut Map<String, Value> {
    write::tables(auth);
    let all = auth.as_object_mut().expect("tables() made an object");
    entry(all, name)
}

pub(super) fn peek<'a>(auth: &'a Value, name: &str) -> Option<&'a Map<String, Value>> {
    auth.get(name).and_then(Value::as_object)
}

/// `grant_list`: the profiles of a grant, which is one name or a list of them.
pub(super) fn grant_list(g: Option<&Value>) -> Vec<String> {
    match g {
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        Some(Value::Array(l)) => l
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// One profile stays the plain string, as `kith-auth` writes it.
pub(super) fn grant_value(list: &[String]) -> Value {
    if list.len() > 1 {
        json!(list)
    } else {
        json!(list[0])
    }
}

/// `once_owner_only`'s cousin: the secret writers are the owner's, and a guest's MCP server runs outside the box.
pub(super) fn owner_only(c: &Ctx, auth: &Value) -> R<()> {
    let me = Rules::new(c, auth).acting();
    if me == "-" || !secrets::is_owner(auth, &me) {
        return usage("refused: not available to this run");
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Origin {
    Kernel,
    Mac,
    Agent,
}

/// `service_file`: `kernel/services/<name>.json`, else this Mac's, else the one the agent brings in its own role.
fn spec_of(c: &Ctx, life: &Life, svc: &str, agent: Option<&str>) -> R<Option<(Origin, Value)>> {
    if svc.is_empty() || svc.contains(['/', '\\']) || svc == "." || svc == ".." {
        return Ok(None);
    }
    let file = format!("{svc}.json");
    let parse = |bytes: &[u8]| {
        serde_json::from_slice::<Value>(bytes)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| Die {
                msg: format!("the service spec of {svc} cannot be read"),
                code: 1,
            })
    };
    // The kernel's folder is not the core's own: its spec comes through the package facts, and a disk that did not answer
    // refuses the write (nothing is committed). This Mac's folder is the core's own; the agent's package is read through
    // the package facts too.
    let Some(kernel) = life.kernel_service(svc) else {
        return Err(Die {
            msg: format!(
                "the service spec of {svc} cannot be read: the disk did not answer, try again"
            ),
            code: 1,
        });
    };
    match &*kernel {
        Found::Bytes(b) => return Ok(Some((Origin::Kernel, parse(b)?))),
        Found::Unreadable => return parse(b"").map(|_| None),
        Found::Absent => {}
    }
    let path = life.machine.join("services").join(&file);
    if path.is_file() {
        let spec = std::fs::read(&path).map_err(|_| Die {
            msg: format!("the service spec of {svc} cannot be read"),
            code: 1,
        })?;
        return Ok(Some((Origin::Mac, parse(&spec)?)));
    }
    if let Some(a) = agent.filter(|a| c.agent_exists(a)) {
        match c.service_file(a, &file) {
            Found::Absent => {}
            Found::Bytes(b) => return Ok(Some((Origin::Agent, parse(&b)?))),
            Found::Unreadable => return parse(b"").map(|_| None),
        }
    }
    Ok(None)
}

pub(super) fn need_service(
    c: &Ctx,
    life: &Life,
    svc: &str,
    agent: Option<&str>,
) -> R<(Origin, Value)> {
    spec_of(c, life, svc, agent)?.map_or_else(
        || {
            die(format!(
                "no service '{svc}' (kernel/services/, or an agent's services/)"
            ))
        },
        Ok,
    )
}

/// `personal(svc)`: a service's profiles belong to someone unless marked shared (logins and browser profiles are).
fn personal(c: &Ctx, life: &Life, svc: &str) -> R<bool> {
    Ok(match spec_of(c, life, svc, None)? {
        None => false,
        Some((_, spec)) => match spec.get("personal") {
            Some(v) => truthy(Some(v)),
            None => matches!(
                spec.get("kind").and_then(Value::as_str),
                Some("login" | "browser")
            ),
        },
    })
}

/// `ensure_profile`: the profile's entry, a host connector's `<id>/host` marked as the host's own. A profile that is new
/// gets its owner as `owner_of` would answer it (m0021): the owner's id (the text `the owner` while none is named) for a
/// personal service, none for a shared one.
fn ensure_profile(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    svc: &str,
    profile: &str,
    agent: Option<&str>,
) -> R<()> {
    refuse_closing(auth, profile)?;
    let fresh = !peek(auth, "profiles").is_some_and(|p| p.contains_key(profile));
    let owner = if fresh && personal(c, life, svc)? {
        Some(secrets::owner(auth).unwrap_or_else(|| "the owner".to_owned()))
    } else {
        None
    };
    // only a host connector's profile (it holds no values) gets one here; a profile with values is given one by the
    // `set` that writes them, which names it (`inc`)
    if fresh && profile == format!("{svc}/host") {
        give_inc(auth, profile, None);
    }
    let host = profile == format!("{svc}/host")
        && matches!(spec_of(c, life, svc, agent)?, Some((Origin::Mac, s)) if !truthy(s.get("secrets")));
    let prof = entry(top(auth, "profiles"), profile);
    if prof.is_empty() && host {
        *prof = host_mark();
    }
    if let Some(o) = owner {
        prof.insert("person".to_owned(), Value::String(o));
    }
    Ok(())
}

/// `cmd_set_stdin` / `cmd_set`, after the Keychain took the values: records `keychain:kith/<profile>#VAR` for each name
/// (a variable already there keeps its place), and with `grant` adds the profile to that agent's grants for the service.
#[allow(clippy::too_many_arguments, reason = "one set is these things")]
pub(crate) fn secret_set(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    profile: &str,
    vars: &[&str],
    ops: &[(&str, &str)],
    grant: Option<&str>,
    inc: Option<&str>,
    existing: bool,
) -> R<Value> {
    owner_only(c, auth)?;
    let (svc, account) = profile.split_once('/').unwrap_or((profile, ""));
    if !(is_label(svc) && is_label(account)) {
        return usage(
            "profiles are named <service>/<account> (account: a-z 0-9 . _ -, at most 40), e.g. github/work",
        );
    }
    if grant.is_some_and(|g| !is_agent(g)) {
        return usage("refused: not an agent name; nothing stored");
    }
    // `--grant` puts the account on the agent's own row (G6): never a person's own
    if grant.is_some() {
        super::own_accounts::refuse_own(auth, profile, "granted to an agent's own row")?;
    }
    if vars.is_empty() && ops.is_empty() {
        return usage("refused: stdin must be one JSON object of VAR: value; nothing stored");
    }
    // A reference is a pointer, not a value, but it names a vault and an item: the refusal never repeats it.
    if ops.iter().any(|(_, r)| !is_op_ref(r)) || ops.iter().any(|(v, _)| vars.contains(v)) {
        return usage(
            "refused: an op reference is op://<vault>/<item>/<field> (no spaces), one per variable; nothing stored",
        );
    }
    let (_, spec) = need_service(c, life, svc, grant)?;
    let names_of = |key: &str| {
        spec.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<&str>>()
    };
    let mut declared = names_of("secrets");
    // The connector migration (O5) copies the host vault's values into `<id>/default` before the service file names them
    // in `secrets` (it writes that only for a migrated row). Only that profile may, and never with a grant: a Key card
    // (`--grant`) cannot use these names. Everything else refuses an undeclared name as before.
    // A migrated row's `optional` and `addable` names (O5K) are taken the same way: the host's add of a key that was empty
    // when the keys moved. `--grant` and any other account refuse them, so a Key card still asks for `secrets` only.
    if profile == format!("{svc}/default") && grant.is_none() {
        declared.extend(names_of("migrating"));
        declared.extend(names_of("optional"));
        declared.extend(names_of("addable"));
    }
    if vars
        .iter()
        .chain(ops.iter().map(|(v, _)| v))
        .any(|v| !(is_var(v) && declared.contains(v)))
    {
        return usage(format!(
            "refused: a name is not one {svc} declares; nothing stored"
        ));
    }
    // The references name the incarnation the values were written for (`keychain:kith/<profile>@<inc>#VAR`), so a
    // re-made account never reads the Keychain items of the one it replaced. A caller that sends none writes the plain
    // reference, as before, which is incarnation `0`; a profile that has one takes no such write.
    if inc.is_none() && peek(auth, "profile_incs").is_some_and(|m| m.contains_key(profile)) {
        return die(format!(
            "{profile} has an incarnation: send it with the values (inc)"
        ));
    }
    let kc = inc.map_or_else(
        || format!("kith/{profile}"),
        |i| format!("kith/{profile}@{i}"),
    );
    // `existing`: a write that must not make the account (the host's add of a key to `<id>/default`). Checked here, in the
    // same transaction as the write, because a Delete of the account can finish between kith-auth's look and this call and
    // the closing mark is gone by then: a set would re-make default with that one key only.
    if existing && !peek(auth, "profiles").is_some_and(|p| p.contains_key(profile)) {
        return die(format!("{profile} is gone; nothing recorded"));
    }
    check_inc(auth, profile, inc)?;
    ensure_owned(auth, c, life, svc, profile, inc)?;
    let refs = entry(top(auth, "profiles"), profile);
    for var in vars {
        refs.insert((*var).to_owned(), json!(format!("keychain:{kc}#{var}")));
    }
    // an op: variable that was a Keychain one leaves its item where it is until the account is deleted
    for (var, r) in ops {
        refs.insert((*var).to_owned(), json!(format!("op:{r}")));
    }
    if let Some(agent) = grant {
        let by_service = entry(top(auth, "grants"), agent);
        let mut have = grant_list(by_service.get(svc));
        if !have.iter().any(|p| p == profile) {
            have.push(profile.to_owned());
        }
        by_service.insert(svc.to_owned(), grant_value(&have));
    }
    Ok(json!({ "ok": true, "inc": inc_of(auth, profile) }))
}

/// `kith-auth unset`: the references of these variables leave the profile, in one locked step. The caller deletes the
/// Keychain items AFTER this answers, so a crash leaves an orphan item (which an `unset` again deletes by its name) and
/// never a reference to a deleted one. A variable the profile does not hold, or a profile that is not there, is skipped
/// (`removed` says which names had a reference): asking twice is the same as asking once. The same refusals as
/// [`secret_set`]: a bad name, a profile being deleted, another incarnation.
pub(crate) fn secret_unset(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    profile: &str,
    vars: &[&str],
    inc: Option<&str>,
) -> R<Value> {
    owner_only(c, auth)?;
    let (svc, account) = profile.split_once('/').unwrap_or((profile, ""));
    if !(is_label(svc) && is_label(account)) {
        return usage(
            "profiles are named <service>/<account> (account: a-z 0-9 . _ -, at most 40), e.g. github/work",
        );
    }
    if vars.is_empty() {
        return usage("refused: name at least one variable; nothing removed");
    }
    need_service(c, life, svc, None)?;
    // No declared-name check, unlike `secret_set`: an unset only narrows, and the host's Delete clears the vault first, which
    // drops the name from the service file's `secrets` before this runs.
    if vars.iter().any(|v| !is_var(v)) {
        return usage("refused: not a variable name; nothing removed");
    }
    refuse_closing(auth, profile)?;
    if !peek(auth, "profiles").is_some_and(|p| p.contains_key(profile)) {
        return Ok(json!({ "ok": true, "removed": [] }));
    }
    if inc.is_none() && peek(auth, "profile_incs").is_some_and(|m| m.contains_key(profile)) {
        return die(format!(
            "{profile} has an incarnation: send it with the names (inc)"
        ));
    }
    check_inc(auth, profile, inc)?;
    let mut removed = Vec::new();
    if let Some(refs) = top(auth, "profiles")
        .get_mut(profile)
        .and_then(Value::as_object_mut)
    {
        for var in vars {
            if refs.shift_remove(*var).is_some() {
                removed.push((*var).to_owned());
            }
        }
    }
    Ok(json!({ "ok": true, "inc": inc_of(auth, profile), "removed": removed }))
}

/// A new profile gets its owner (see [`ensure_profile`]) without the host-store mark, which only a grant gives, and its
/// incarnation: the caller's (`wanted`, checked by `check_inc`) or a minted one. A profile that is being deleted is not set.
fn ensure_owned(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    svc: &str,
    profile: &str,
    wanted: Option<&str>,
) -> R<()> {
    refuse_closing(auth, profile)?;
    if peek(auth, "profiles").is_some_and(|p| p.contains_key(profile)) {
        return Ok(());
    }
    if let Some(w) = wanted {
        give_inc(auth, profile, Some(w));
    }
    let owner = if personal(c, life, svc)? {
        Some(secrets::owner(auth).unwrap_or_else(|| "the owner".to_owned()))
    } else {
        None
    };
    let prof = entry(top(auth, "profiles"), profile);
    if let Some(o) = owner {
        prof.insert("person".to_owned(), Value::String(o));
    }
    Ok(())
}

/// What `do_grant` is asked: agents (`agent` or `agent@person`), the service, the profiles, and (`connect`) the grants the
/// caller saw, so a concurrent change is refused rather than overwritten: by value (`if_have`) or, better, by the revision
/// of the row (`if_rev`), which a disconnect and a reconnect to the same value still moves.
pub(crate) struct GrantArgs<'a> {
    pub agents: &'a [&'a str],
    pub service: &'a str,
    pub profiles: &'a [&'a str],
    pub known_only: bool,
    pub if_have: Option<&'a Map<String, Value>>,
    pub if_rev: Option<&'a Map<String, Value>>,
    /// The host's give-a-key: the profiles join what each agent holds for the service, in this same step, and each must
    /// already exist. Nothing is replaced and no profile is made, so a revoke that ran first is not undone.
    pub add: bool,
}

/// `do_grant` and `connect`'s write.
pub(crate) fn secret_grant(auth: &mut Value, c: &Ctx, life: &Life, a: &GrantArgs) -> R<Value> {
    owner_only(c, auth)?;
    let svc = a.service;
    let base = |n: &str| n.split_once('@').map_or(n, |(b, _)| b).to_owned();
    if a.agents.is_empty() {
        return usage("no agent named");
    }
    if a.agents.iter().any(|n| !plain(n)) || !plain(svc) || a.profiles.iter().any(|p| !plain(p)) {
        return usage("a name may not be empty or hold a control character");
    }
    need_service(c, life, svc, a.agents.first().map(|n| base(n)).as_deref())?;
    if a.known_only {
        for n in a.agents {
            if let Some(why) = c.unreadable(&base(n)) {
                return die(why);
            }
            if !c.agent_exists(&base(n)) && !matches!(*n, "bridge" | "serve") {
                return die(format!("no agent '{n}' (kith ls)"));
            }
        }
    }
    // An `agent@person` row is written only while that person is not revoked or suspended, in this same transaction: a
    // revoke that found no row to cut changes nothing a stale connect could see, so the check is made here.
    for n in a.agents {
        if let Some((_, person)) = n.split_once('@') {
            need_person(auth, person)?;
            if secrets::cut_off(auth, &secrets::canonical(auth, person)) {
                return die(format!(
                    "{person} is revoked or suspended: nothing is granted to {n}"
                ));
            }
        }
    }
    if a.profiles.is_empty()
        || a.profiles
            .iter()
            .any(|p| !p.starts_with(&format!("{svc}/")))
    {
        return usage(format!("a {svc} grant takes {svc}/<account> profiles"));
    }
    // A host profile the connector migration retired (`people.secretRepoint`) is written as the account its grants went to,
    // so a `connect` that read the file before the move still lands on a working account. That account missing or being
    // deleted refuses the write (the model: a grant never names an account with no values).
    let mut profiles: Vec<String> = Vec::with_capacity(a.profiles.len());
    for p in a.profiles {
        let to = retired_to(auth, p).map(str::to_owned);
        if let Some(to) = &to {
            refuse_closing(auth, to)?;
            if !peek(auth, "profiles").is_some_and(|ps| ps.contains_key(to.as_str())) {
                return die(format!(
                    "{p} moved to {to}, which does not exist; look again and retry"
                ));
            }
        }
        let p = to.unwrap_or_else(|| (*p).to_owned());
        if !profiles.contains(&p) {
            profiles.push(p);
        }
    }
    // A stale connect names a profile the caller saw; one that is gone since (a delete finished and its mark with it) is
    // not made again by it. Only a host connector's profile may be made here, by a checked write (`ifRev`, or `ifHave`
    // from an older caller); a plain grant, which checks nothing, still makes a profile (`kith-auth grant`).
    if (a.if_rev.is_some() || a.if_have.is_some())
        && let Some(p) = profiles.iter().find(|p| {
            **p != format!("{svc}/host")
                && !peek(auth, "profiles").is_some_and(|ps| ps.contains_key(p.as_str()))
        })
    {
        return die(format!(
            "{p} does not exist (it may have been deleted while this ran); look again and retry"
        ));
    }
    if let Some(seen) = a.if_have {
        for (agent, want) in seen {
            let now = grant_list(
                peek(auth, "grants")
                    .and_then(|g| g.get(agent))
                    .and_then(|g| g.get(svc)),
            );
            let want: Vec<String> = want
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            if now != want {
                return die(format!(
                    "{agent}'s {svc} grant changed while this ran; look again and retry"
                ));
            }
        }
    }
    if let Some(seen) = a.if_rev {
        // the revision of every row written, not only of some of them
        if let Some(n) = a.agents.iter().find(|n| !seen.contains_key(**n)) {
            return usage(format!("ifRev must name every agent written, not {n}"));
        }
        for (agent, want) in seen {
            let Some(want) = want.as_u64() else {
                return usage("ifRev takes a revision number for each agent");
            };
            if rev_of(auth, agent, svc) != want {
                return die(format!(
                    "{agent}'s {svc} grant changed while this ran; look again and retry"
                ));
            }
        }
    }
    if a.add
        && let Some(p) = profiles
            .iter()
            .find(|p| !peek(auth, "profiles").is_some_and(|ps| ps.contains_key(p.as_str())))
    {
        return die(format!("{p} does not exist; nothing was granted"));
    }
    // A write that takes a guest's own account off a row (which turns their switch off, G8) cannot also put one on it: the
    // check below would read the switch before it went off. Refused before anything changes. An add takes nothing off.
    for n in a.agents.iter().filter(|_| !a.add) {
        let takes_own = grant_list(
            peek(auth, "grants")
                .and_then(|g| g.get(*n))
                .and_then(|g| g.get(svc)),
        )
        .iter()
        .any(|p| !profiles.contains(p) && super::own_accounts::is_by_person(auth, p));
        if takes_own
            && profiles
                .iter()
                .any(|p| super::own_accounts::is_by_person(auth, p))
        {
            return die(format!(
                "{n}'s {svc} grant holds a person's own account: take it off first, then grant"
            ));
        }
    }
    // a guest's own account goes only onto their own row, and only while the owner's switch is on
    for n in a.agents {
        for p in &profiles {
            super::own_accounts::check_owner_grant(auth, n, p)?;
        }
    }
    let first = a.agents.first().map(|n| base(n));
    for p in &profiles {
        ensure_profile(auth, c, life, svc, p, first.as_deref())?;
    }
    for agent in a.agents {
        let held = grant_list(
            peek(auth, "grants")
                .and_then(|g| g.get(*agent))
                .and_then(|g| g.get(svc)),
        );
        let mut list = if a.add { held.clone() } else { Vec::new() };
        for p in &profiles {
            if !list.contains(p) {
                list.push(p.clone());
            }
        }
        // a guest's own account this write replaces counts as the owner taking it off: the switch goes off with it (G8)
        let replaced: Vec<String> = held.into_iter().filter(|p| !list.contains(p)).collect();
        super::own_accounts::owner_cut(auth, agent, &replaced);
        entry(top(auth, "grants"), agent).insert(svc.to_owned(), grant_value(&list));
    }
    Ok(json!({ "ok": true }))
}

/// `cmd_revoke` (all of a service's grants, or one `profile`) and `cmd_disconnect` (`drop_host`): a host profile nobody
/// else holds goes with its last grant; a keyed profile is the owner's to keep.
pub(crate) fn secret_revoke(
    auth: &mut Value,
    c: &Ctx,
    agent: &str,
    svc: &str,
    profile: Option<&str>,
    drop_host: bool,
    if_rev: Option<u64>,
) -> R<Value> {
    owner_only(c, auth)?;
    if !plain(agent) || !plain(svc) || profile.is_some_and(|p| !plain(p)) {
        return usage("a name may not be empty or hold a control character");
    }
    if if_rev.is_some_and(|r| rev_of(auth, agent, svc) != r) {
        return die(format!(
            "{agent}'s {svc} grant changed while this ran; look again and retry"
        ));
    }
    // the owner taking a guest's own account off their row turns the switch off in the same write (G8)
    let on_row = grant_list(
        peek(auth, "grants")
            .and_then(|g| g.get(agent))
            .and_then(|g| g.get(svc)),
    );
    let named: Vec<String> = match profile {
        Some(p) => on_row.into_iter().filter(|x| x == p).collect(),
        None => on_row,
    };
    super::own_accounts::owner_cut(auth, agent, &named);
    let grants = top(auth, "grants");
    if let Some(p) = profile {
        let by_service = entry(grants, agent);
        let left: Vec<String> = grant_list(by_service.get(svc))
            .into_iter()
            .filter(|x| x != p)
            .collect();
        if left.is_empty() {
            by_service.shift_remove(svc);
        } else {
            by_service.insert(svc.to_owned(), grant_value(&left));
        }
        if by_service.is_empty() {
            grants.shift_remove(agent);
        }
        return Ok(json!({ "ok": true }));
    }
    if !drop_host {
        // `revoke <agent> <service>`: the file keeps the agent's (now empty) row, which the tables do not tell apart
        if let Some(by_service) = grants.get_mut(agent).and_then(Value::as_object_mut) {
            by_service.shift_remove(svc);
        }
        return Ok(json!({ "ok": true }));
    }
    let held = grant_list(grants.get(agent).and_then(|g| g.get(svc)));
    if held.is_empty() {
        return Ok(json!({ "ok": true }));
    }
    if let Some(by_service) = grants.get_mut(agent).and_then(Value::as_object_mut) {
        by_service.shift_remove(svc);
        if by_service.is_empty() {
            grants.shift_remove(agent);
        }
    }
    for p in held {
        let held_by_another = peek(auth, "grants").is_some_and(|g| {
            g.values().any(|by| {
                by.as_object()
                    .is_some_and(|by| by.values().any(|v| grant_list(Some(v)).contains(&p)))
            })
        });
        let host = peek(auth, "profiles")
            .and_then(|ps| ps.get(&p))
            .is_some_and(is_host_store);
        if host && !held_by_another {
            top(auth, "profiles").shift_remove(&p);
        }
    }
    Ok(json!({ "ok": true }))
}

/// The `env` writer: `VAR=value` sets (a new variable goes last, a changed one keeps its place), `VAR=` clears. A
/// service left with no variable, and an agent left with no service, go.
pub(crate) fn secret_env(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    agent: &str,
    svc: &str,
    pairs: &[(&str, &str)],
) -> R<Value> {
    owner_only(c, auth)?;
    if !plain(agent) || !plain(svc) {
        return usage("a name may not be empty or hold a control character");
    }
    need_service(c, life, svc, Some(agent))?;
    if pairs.is_empty() {
        return Ok(json!({ "ok": true }));
    }
    if pairs.iter().any(|(var, _)| !plain(var)) {
        return usage("expected VAR=value, got ''");
    }
    let env = top(auth, "env");
    let mine = entry(entry(env, agent), svc);
    for (var, value) in pairs {
        if value.is_empty() {
            mine.shift_remove(*var);
        } else {
            mine.insert((*var).to_owned(), json!(value));
        }
    }
    if mine.is_empty() {
        entry(env, agent).shift_remove(svc);
    }
    if env
        .get(agent)
        .and_then(Value::as_object)
        .is_some_and(Map::is_empty)
    {
        env.shift_remove(agent);
    }
    Ok(json!({ "ok": true }))
}

/// `cmd_owner`: whose a profile is. `-` makes it shared (stored `*`), `default` stores what `owner_of` answers for its
/// service (the owner's id for a personal one, none for a shared one: the table has no "unset"), a person's id needs
/// that person now, in this same step.
pub(crate) fn secret_owner(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    profile: &str,
    person: &str,
) -> R<Value> {
    owner_only(c, auth)?;
    if !peek(auth, "profiles").is_some_and(|p| p.contains_key(profile)) {
        return die(format!("no profile '{profile}'"));
    }
    super::own_accounts::refuse_own(auth, profile, "handed to someone else")?;
    let set = match person {
        "-" => Some("*".to_owned()),
        "default" => {
            let svc = profile.split_once('/').map_or(profile, |(s, _)| s);
            if personal(c, life, svc)? {
                Some(secrets::owner(auth).unwrap_or_else(|| "the owner".to_owned()))
            } else {
                None
            }
        }
        id => {
            need_person(auth, id)?;
            Some(id.to_owned())
        }
    };
    let prof = entry(top(auth, "profiles"), profile);
    match set {
        Some(p) => {
            prof.insert("person".to_owned(), Value::String(p));
        }
        None => {
            prof.shift_remove("person");
        }
    }
    Ok(json!({ "ok": true }))
}

/// `cmd_share`: lends a profile to people (`remove`: takes it back). Every id must be a person now, in this step; the
/// list keeps its order, drops repeats, and an empty one is none.
pub(crate) fn secret_share(
    auth: &mut Value,
    c: &Ctx,
    profile: &str,
    ids: &[&str],
    remove: bool,
) -> R<Value> {
    owner_only(c, auth)?;
    if !peek(auth, "profiles").is_some_and(|p| p.contains_key(profile)) {
        return die(format!("no profile '{profile}'"));
    }
    super::own_accounts::refuse_own(auth, profile, "lent")?;
    for id in ids {
        need_person(auth, id)?;
    }
    let prof = entry(top(auth, "profiles"), profile);
    let have = grant_list(prof.get("with"));
    let lent: Vec<String> = if remove {
        have.into_iter()
            .filter(|x| !ids.contains(&x.as_str()))
            .collect()
    } else {
        let mut all = have;
        for id in ids {
            if !all.iter().any(|x| x == id) {
                all.push((*id).to_owned());
            }
        }
        all
    };
    if lent.is_empty() {
        prof.shift_remove("with");
    } else {
        prof.insert("with".to_owned(), json!(lent));
    }
    Ok(json!({ "ok": true }))
}

/// What `browser` says of a name that would leave `<machine>/browsers` (kith-auth says the same).
const BROWSER_NAME: &str = "a browser profile is browser/<name>, a name with no / and not . or ..";

/// `browser <profile> [<browser>]`: a missing profile is made with the owner `owner_of` gives (a browser profile is
/// personal), and the browser is recorded when named. The note and the grantee list are the caller's to print.
pub(crate) fn secret_browser(
    auth: &mut Value,
    c: &Ctx,
    life: &Life,
    profile: &str,
    browser: Option<&str>,
) -> R<Value> {
    owner_only(c, auth)?;
    let name = if profile.starts_with("browser/") {
        profile.to_owned()
    } else {
        format!("browser/{profile}")
    };
    // The name is a folder under `<machine>/browsers`: it may not leave it (kith-auth refuses the same). Empty names and
    // control characters are refused as the other writers do.
    let account = name.trim_start_matches("browser/");
    if !plain(&name) || browser.is_some_and(|b| !plain(b)) {
        return usage("a name may not be empty or hold a control character");
    }
    if account.is_empty() || account.contains(['/', '\\']) || account == "." || account == ".." {
        return usage(BROWSER_NAME);
    }
    ensure_owned(auth, c, life, "browser", &name, None)?;
    if let Some(b) = browser {
        entry(top(auth, "profiles"), &name).insert("browser".to_owned(), json!(b));
    }
    Ok(json!({ "ok": true }))
}
