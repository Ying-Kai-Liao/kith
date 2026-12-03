//! The migration of installed key connectors from the host's vault into kith-auth accounts (plan 7.5, option B; design
//! `o5-design.md`, model `AccountGrantsO5.tla`): each connector's keys are copied into the account `<id>/default`, the
//! agents' grants of `<id>/host` are moved there, and only then is the row marked `migrated`, so the mirror starts the
//! server through `kith-auth exec` and the host stops serving its values.
//!
//! One connector at a time, from a single task that is nudged (`wake`) after the vault opens, after a connector write that
//! leaves a candidate, and at start when the catalog shows one. It runs only on a Mac whose authority is on the core, and it
//! never holds `connector_lock` across a subprocess or a core call. The steps, each safe to repeat; a crash anywhere
//! restarts at m1:
//!
//! 1. **m1**, under the lock: read the row, the values it would copy and a fingerprint of the row's inputs.
//! 2. **m2**: the core is not closing the connector or `<id>/default` (a precheck; the writes check it again themselves).
//! 3. **m3**: `kith-auth set <id>/default --stdin-json`, the values on stdin only. Until the mark the vault is the truth, so
//!    every pass writes the values again into the existing incarnation: that makes it idempotent and picks up edits.
//! 4. **m4**: `people.secretRepoint`, which moves every grant row of `<id>/host` to `<id>/default` in one transaction, if
//!    `<id>/default` is still the incarnation the values went to.
//! 5. **m5**, under the lock: the row is still there and its fingerprint is unchanged, so `migrated` and `migrated_inc` are
//!    set (and the mirror rewritten by the same write). An edit, an update or a removal in between wins: no mark, and the
//!    next pass copies again.
//!
//! The vault's values stay (an older host still reads them). A value is never on an argument list, in a log, an error, the
//! catalog or the mirror: it is on one `kith-auth` child's stdin, in a `Zeroizing` buffer. Kinds: key stdio and key remote
//! only, and only a row that would have a `Launch` (`Launch::would_be`). Sign-in, Composio and no-secret connectors stay as
//! they are.

use super::catalog::{self, Entry};
use super::launch::{Item, Launch};
use super::{Connector, connectors, update_connectors};
use crate::LockExt;
use crate::api::authority;
use crate::hub::Hub;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use zeroize::Zeroizing;

const FIRST_WAIT: Duration = Duration::from_secs(2);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const OP_PROFILE: &str = "onepassword/default";
const OP_TOKEN_VAR: &str = "OP_SERVICE_ACCOUNT_TOKEN";
/// The vault slot of the 1Password service-account token (`passwords`).
const OP_SLOT: &str = "credential.1password";
/// What kith-auth takes of one value (`MAX_VALUE`).
const MAX_VALUE: usize = 1536;

/// One task serves every nudge: a nudge that arrives while a pass runs leaves one permit, so a second pass follows.
static WAKE: Notify = Notify::const_new();
/// Reasons already reported, so a log line comes once per run and not on every pass.
static REPORTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Asks the driver for a pass. Cheap, and safe from anywhere (a lock held, a sync context).
pub fn wake() {
    WAKE.notify_one();
}

/// A catalog row the driver would move: a key stdio or remote connector, not migrated, with names to copy.
pub fn is_candidate(e: &Entry) -> bool {
    matches!(e.kind.as_str(), "local" | "remote") && e.auth == "none" && !e.migrated && !e.migrating.is_empty()
}

/// Nudges when the entries just written hold a candidate: a host with nothing to move never wakes the Keychain.
pub fn wake_for(entries: &[Entry]) {
    if entries.iter().any(is_candidate) {
        wake();
    }
}

/// Starts the driver. It waits for its first nudge; a catalog from an earlier run that shows a candidate gives it.
pub fn start(hub: &Arc<Hub>) {
    if let Ok(Some(entries)) = catalog::read(&hub.store) {
        wake_for(&entries);
    }
    let hub = hub.clone();
    tokio::spawn(async move {
        loop {
            WAKE.notified().await;
            run(&hub).await;
        }
    });
}

/// Passes until nothing is left to retry; a failure that may heal (the core is down, the Keychain is sealed) waits 2 s,
/// doubling to 60 s, as the catalog backfill does.
async fn run(hub: &Arc<Hub>) {
    let mut wait = FIRST_WAIT;
    loop {
        if !authority::switched_now() {
            report(
                "authority",
                "the keys are not moved into kith-auth accounts: this Mac's authority is not on the core",
            );
            return;
        }
        // The catalog says what is left without waking the Keychain.
        let ids: Vec<String> = match catalog::read(&hub.store) {
            Ok(Some(entries)) => entries.iter().filter(|e| is_candidate(e)).map(|e| e.id.clone()).collect(),
            _ => return,
        };
        if ids.is_empty() {
            return;
        }
        let again = match super::vault::unlock_if_sealed(hub, "connectors".into()).await {
            Ok(()) => pass(&hub.store, &AuthPorts, &ids, None).await.retry,
            Err(error) => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "couldn't open the vault to move connector keys; trying again"
                );
                true
            }
        };
        if !again {
            return;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

/// Logs `why` once per run for `key`.
fn report(key: &str, why: &str) {
    let mut seen = REPORTED.locked();
    if !seen.iter().any(|k| k == key) {
        tracing::info!(connector = key, "{why}");
        seen.push(key.to_owned());
    }
}

// MARK: what the driver asks of kith-auth and the core

/// The three things a pass asks of the outside, so a test can stand in for them. Nothing here takes a value on an argument
/// list: `set` has its values on stdin.
pub trait Ports {
    /// The tables kith-auth decides from (`authority::secrets_view`): grants, profiles, incarnations, closing marks.
    async fn view(&self) -> Result<Value>;
    /// `kith-auth set <profile> --stdin-json [--existing]` with `body` as its whole stdin. `existing`: refused when the
    /// profile does not exist, before anything is written (the host's own writes after the mark; the migration makes it).
    async fn set(&self, profile: &str, body: Zeroizing<Vec<u8>>, existing: bool) -> Result<()>;
    /// `kith-auth unset <profile> VAR...`: the account loses these keys (reference first, then its Keychain items). A key
    /// the account doesn't hold is skipped.
    async fn unset(&self, profile: &str, vars: &[String]) -> Result<()>;
    /// `people.secretRepoint {service, from: <service>/host, to: <service>/default, toInc}`.
    async fn repoint(&self, service: &str, to_inc: &str) -> Result<()>;
}

pub struct AuthPorts;

impl Ports for AuthPorts {
    async fn view(&self) -> Result<Value> {
        authority::secrets_view().await
    }

    async fn set(&self, profile: &str, body: Zeroizing<Vec<u8>>, existing: bool) -> Result<()> {
        let mut args = vec!["set", profile, "--stdin-json"];
        if existing {
            args.push("--existing");
        }
        let ran =
            crate::cards::secret::kith_auth(&args, Some(body)).await.ok_or_else(|| anyhow!("kith-auth didn't run"))?;
        // Its stderr is never read; its answer names the profile it wrote.
        let said: Value =
            serde_json::from_slice(ran.stdout.split(|b| *b == b'\n').next().unwrap_or_default()).unwrap_or_default();
        if !ran.ok || said["profile"] != profile {
            bail!("kith-auth did not take the keys for {profile}");
        }
        Ok(())
    }

    async fn unset(&self, profile: &str, vars: &[String]) -> Result<()> {
        let mut args = vec!["unset", profile];
        args.extend(vars.iter().map(String::as_str));
        args.push("--json");
        let ran = crate::cards::secret::kith_auth(&args, None).await.ok_or_else(|| anyhow!("kith-auth didn't run"))?;
        // As for `set`: its stderr is never read; its answer names the profile it changed.
        let said: Value =
            serde_json::from_slice(ran.stdout.split(|b| *b == b'\n').next().unwrap_or_default()).unwrap_or_default();
        if !ran.ok || said["ok"] != true || said["profile"] != profile {
            bail!("kith-auth did not remove the keys from {profile}");
        }
        Ok(())
    }

    async fn repoint(&self, service: &str, to_inc: &str) -> Result<()> {
        authority::owner_call("people.secretRepoint", repoint_params(service, to_inc), false).await.map(drop)
    }
}

/// The core's params for the re-point, exactly: a row that doesn't fit the method is refused by its strict check.
pub(super) fn repoint_params(service: &str, to_inc: &str) -> Value {
    json!({
        "service": service,
        "from": format!("{service}/host"),
        "to": format!("{service}/default"),
        "toInc": to_inc,
        "viaSwitch": true,
    })
}

/// `{"VAR": "value", "VAR2": {"op": "op://..."}}` for `set --stdin-json`, in a buffer that is wiped when dropped and never
/// grows (room for every byte to become a six-byte escape: a growth would leave a copy behind).
pub(super) fn stdin_json(items: &[(String, Item)]) -> Zeroizing<Vec<u8>> {
    let size = |i: &Item| match i {
        Item::Value(v) => v.len(),
        Item::Op(r) => r.len() + 8,
    };
    let room: usize = items.iter().map(|(k, i)| (k.len() + size(i)) * 6 + 8).sum::<usize>() + 8;
    let mut body = Zeroizing::new(Vec::with_capacity(room));
    body.push(b'{');
    for (n, (name, item)) in items.iter().enumerate() {
        if n > 0 {
            body.push(b',');
        }
        // Writing to a Vec cannot fail.
        let _ = serde_json::to_writer(&mut *body, name);
        body.push(b':');
        match item {
            Item::Value(v) => drop(serde_json::to_writer(&mut *body, v.as_str())),
            Item::Op(r) => {
                body.extend_from_slice(br#"{"op":"#);
                let _ = serde_json::to_writer(&mut *body, r);
                body.push(b'}');
            }
        }
    }
    body.push(b'}');
    body
}

/// Writes `items` into `<id>/default` (a credential edit of a migrated row, MUST 5). `existing`: the account must be there
/// already (every write after the mark); the migration's own copy makes it.
pub(super) async fn write_account(
    ports: &impl Ports,
    id: &str,
    items: &[(String, Item)],
    existing: bool,
) -> Result<()> {
    ports.set(&format!("{id}/default"), stdin_json(items), existing).await
}

/// `unset <id>/default VAR...` for the keys a Delete cleared.
pub(super) async fn remove_from_account(ports: &impl Ports, id: &str, vars: &[String]) -> Result<()> {
    ports.unset(&format!("{id}/default"), vars).await
}

// MARK: the pass

/// Where a test stops a pass, as a crash would: right after the step ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    M1,
    M2,
    M3,
    M4,
    M5,
}

/// The "crash" a test injects: everything up to and including the step happened, nothing after.
#[derive(Debug)]
pub struct Crash(pub Step);

impl std::fmt::Display for Crash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "stopped after {:?}", self.0)
    }
}

impl std::error::Error for Crash {}

fn halt(stop: Option<Step>, after: Step) -> Result<()> {
    if stop == Some(after) { Err(anyhow::Error::new(Crash(after))) } else { Ok(()) }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The row is migrated: the account holds the keys, the grants name it, the mark is set.
    Marked,
    /// Nothing to do, and not for want of trying again (gone, already migrated, can't be cut, being removed).
    Skipped,
    /// The row changed under the pass (an edit, an update, a removal): nothing was marked; the next pass starts over.
    Changed,
}

/// What a pass tells its caller.
pub struct Pass {
    /// Something may heal with time (a core that did not answer, a row that changed): try again after a wait.
    pub retry: bool,
}

/// One pass over `ids`, one connector at a time. A failure of one never stops the others.
pub async fn pass(store: &crate::store::Store, ports: &impl Ports, ids: &[String], stop: Option<Step>) -> Pass {
    let mut retry = false;
    for id in ids {
        match migrate_one(store, ports, id, stop).await {
            Ok(Outcome::Marked) => tracing::info!(connector = %id, "the keys now live in kith-auth"),
            Ok(Outcome::Skipped) => {}
            Ok(Outcome::Changed) => retry = true,
            Err(error) => {
                tracing::warn!(connector = %id, error = format!("{error:#}"), "couldn't move the keys into kith-auth yet");
                retry = true;
            }
        }
    }
    Pass { retry }
}

/// What m1 read: the values to copy and what they were read from.
struct Snapshot {
    fingerprint: String,
    launch: Launch,
    items: Vec<(String, Item)>,
    /// The 1Password service-account token of the vault, read only when an item is an `op://` reference.
    op_token: Option<Zeroizing<String>>,
}

/// A hash of every input the launch and the values come from, so m5 can tell the row is the one m1 read (a removal, an
/// edit, an update or a re-install in between changes it). Never kept past the pass, and it holds no value.
fn fingerprint(c: &Connector) -> String {
    let inputs = Zeroizing::new(
        serde_json::to_vec(&(&c.command, &c.args, &c.secret_args, &c.env, &c.url, &c.headers, c.oauth.is_some()))
            .unwrap_or_default(),
    );
    let mut hex = String::new();
    for byte in Sha256::digest(&*inputs) {
        // Writing to a String cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// What kith-auth's `set` takes (`bad_value`, `op_ref_ok`): a value it would refuse leaves the connector where it is.
fn acceptable(item: &Item) -> bool {
    match item {
        Item::Value(v) => !v.is_empty() && !v.contains('\0') && v.len() <= MAX_VALUE,
        Item::Op(r) => {
            let parts: Vec<&str> = r.strip_prefix("op://").map(|p| p.split('/').collect()).unwrap_or_default();
            (3..=4).contains(&parts.len())
                && parts.iter().all(|p| !p.is_empty())
                && r.len() <= 512
                && !r.contains('?')
                && !r.chars().any(|c| c.is_whitespace() || c.is_control())
        }
    }
}

/// A launch and the values it copies, by account name.
pub type Movable = (Launch, Vec<(String, Item)>);

/// What the row would move, or why it never can: a pure reading of the row, so the catalog names only keys that will move
/// and a row the driver always skips doesn't wake it (or the vault) on every write.
pub fn movable(c: &Connector) -> std::result::Result<Movable, &'static str> {
    let Some(launch) = Launch::would_be(c) else { return Err("its row can't start through kith-auth") };
    let Some(items) = launch.copies(c) else { return Err("its keys can't be told apart from its settings") };
    if !items.iter().all(|(_, i)| acceptable(i)) {
        return Err("a key is a value kith-auth would refuse");
    }
    Ok((launch, items))
}

/// m1. Under the connector lock; None says why the row is not for the driver.
fn read_row(store: &crate::store::Store, id: &str) -> Result<std::result::Result<Snapshot, &'static str>> {
    let guard = store.connector_lock.locked();
    let all = connectors(store)?;
    let Some(c) = all.iter().find(|c| c.id == id) else { return Ok(Err("it is gone")) };
    if c.migrated {
        return Ok(Err("it is already moved"));
    }
    let (launch, items) = match movable(c) {
        Ok(m) => m,
        Err(why) => return Ok(Err(why)),
    };
    let fingerprint = fingerprint(c);
    drop(guard);
    let op_token = if items.iter().any(|(_, i)| matches!(i, Item::Op(_))) {
        super::vault::read(store, OP_SLOT)?.filter(|t| !t.is_empty()).map(Zeroizing::new)
    } else {
        None
    };
    Ok(Ok(Snapshot { fingerprint, launch, items, op_token }))
}

/// Whether the core is closing the connector or its default account (a removal is under way).
pub(super) fn closing(view: &Value, id: &str) -> bool {
    view["closing_services"].get(id).is_some() || view["closing_profiles"].get(format!("{id}/default")).is_some()
}

/// The incarnation of `profile` as the core reads it: `profile_incs`, and `0` for an account made before incarnations.
fn inc_of(view: &Value, profile: &str) -> String {
    view["profile_incs"][profile].as_str().filter(|i| !i.is_empty()).unwrap_or("0").to_owned()
}

/// One connector, m1 to m5. Every step is safe to repeat, and a crash anywhere restarts at m1.
pub async fn migrate_one(
    store: &crate::store::Store,
    ports: &impl Ports,
    id: &str,
    stop: Option<Step>,
) -> Result<Outcome> {
    // m1
    let snapshot = match read_row(store, id)? {
        Ok(s) => s,
        Err(why) => {
            report(&format!("{id}:{why}"), &format!("{id}: not moved ({why})"));
            return Ok(Outcome::Skipped);
        }
    };
    halt(stop, Step::M1)?;
    // m2
    if closing(&ports.view().await?, id) {
        return Ok(Outcome::Skipped);
    }
    halt(stop, Step::M2)?;
    // m3: the 1Password token first, when a key is a reference and kith-auth holds none (a token it has is kept).
    if let Some(token) = &snapshot.op_token {
        let view = ports.view().await?;
        if view["profiles"][OP_PROFILE].get(OP_TOKEN_VAR).is_none() {
            let item = [(OP_TOKEN_VAR.to_owned(), Item::Value(token.clone()))];
            ports.set(OP_PROFILE, stdin_json(&item), false).await?;
        }
    }
    write_account(ports, id, &snapshot.items, false).await?;
    let profile = format!("{id}/default");
    let view = ports.view().await?;
    let refs = &view["profiles"][profile.as_str()];
    if let Some(name) = snapshot.launch.secrets.iter().find(|n| refs.get(n.as_str()).is_none()) {
        bail!("{profile} does not hold {name} after the copy");
    }
    let to_inc = inc_of(&view, &profile);
    drop(snapshot.items);
    halt(stop, Step::M3)?;
    // m4
    ports.repoint(id, &to_inc).await?;
    halt(stop, Step::M4)?;
    // m5
    let fp = snapshot.fingerprint;
    let marked = update_connectors(store, |all| {
        match all.iter_mut().find(|c| c.id == id) {
            Some(c) if !c.migrated && fingerprint(c) == fp && Launch::would_be(c).is_some() => {
                c.migrated = true;
                c.migrated_inc = Some(to_inc.clone());
                Ok(())
            }
            // Nothing is written: the closure fails before the vault is touched.
            _ => bail!(RowChanged),
        }
    });
    match marked {
        Ok(()) => {
            halt(stop, Step::M5)?;
            Ok(Outcome::Marked)
        }
        Err(e) if e.downcast_ref::<RowChanged>().is_some() => Ok(Outcome::Changed),
        Err(e) => Err(e),
    }
}

#[derive(Debug)]
struct RowChanged;

impl std::fmt::Display for RowChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the connector changed while its keys were being moved")
    }
}

impl std::error::Error for RowChanged {}

// Unix-only like the api rig it runs on (a real kith-auth).
#[cfg(all(test, unix))]
#[path = "migrate_tests.rs"]
mod tests;
