//! kith-core: the sealed core (docs/plans/runtime-design.md). It is the only writer of core.db and, later, the only
//! place decisions are made. Product modules call its API and never its tables; this crate's public surface is the
//! few entry points below, everything else is `pub(crate)`.
//! `kernel/tests/kith-core-boundary-check` fails when that stops being true.
//!
//! M0a is the foundation: core.db with its lifetime lock and generation, owner-only permissions, the marker that refuses
//! an empty start, and embedded mode. Calls go through the method table of `kith-api` ([`Core::call`]). M0c puts the
//! daemon in front ([`Daemon`]: the owner socket, the version hello, the link to the holder) and gives the CLI its way
//! in ([`reach`]).
//!
//! Three ways in, each of which takes the lifetime lock and bumps the generation under it:
//! - [`start`]: the daemon. Checks the file, migrates an older one.
//! - [`migrate`]: the explicit migrate entry point (`kith migrate`).
//! - [`open_embedded`]: one command in its own process. Creates a fresh core.db but never migrates one that exists,
//!   and runs no claim transactions. If the lock is held it does not wait: it answers [`Embedded::DaemonRunning`]
//!   (the caller then asks the daemon). Two embedded commands at once behave the same way: the second one finds the
//!   lock held.
//!
//!   The one exception, until M2-18: [`call_authority_embedded`] runs the five writes in [`EMBEDDED_WRITES`] (kith-auth's
//!   mirror of a revoke, with no daemon up) and the ten routed reads in [`EMBEDDED_READS`] (as reads, through the switch). Each is a claim transaction, and a removal ends the person's claims
//!   (`revoke_everywhere`). That is safe because they only narrow access: four take it away, and `people.undo` puts
//!   back exactly what a suspension took. They run under the lock at the current generation, take no claim and say no
//!   hello to a holder. The kills they return are dropped, and the next daemon's `end_gone` sends them again. Any
//!   other method, a write that widens access included (and `people.botsCap` with an amount), is refused there. (docs/plans/runtime-design.md, M0a.)

// M3-9a: account state in core.db and the read-only `account.*` rows; nothing writes it but the import and the tests.
#[allow(
    dead_code,
    reason = "the import and the rows are its callers; runs switch later"
)]
mod accounts;
// Nothing outside the tests calls it until the host and the CLI are switched to core.db (M2-9 onward). On Windows it is
// born switched (`switched`): the same rules (`kith_kernel::access`), no import and no cutover.
#[allow(dead_code)]
mod authority;
// The ask tree and ledger (M3-8a, P2-3): nothing calls it but the daemon's `ask.*` rows and the tests; `kith-ask` switches at
// M3-10. No Unix call of its own (the windows job builds it); the one row that needs the Unix-only `revoke_order` is gated.
#[allow(dead_code, reason = "first callers are the switch of kith-ask (M3-10)")]
mod asks;
mod call;
// Nothing calls the store but the daemon's cards rows and the tests: the host's callers switch in lane H, and the raise,
// claim and close verbs get theirs there and in M2-12.
#[allow(dead_code, reason = "first callers are lane H")]
mod cards;
// The claim code (M3-2): the holder pipes, the warm runner and `terminal.open` call it from M3-4 on.
#[allow(dead_code, reason = "first callers are M3-4, M3-5 and M3-11")]
mod conversations;
// The module-keyed cutover framework (M3-10a): `kith migrate step|status`, `kith rollback`. No module registered yet.
#[cfg(unix)]
#[allow(
    dead_code,
    reason = "lanes register their modules at their switch (M3-10b..g, M2-23)"
)]
mod cutover;
mod daemon;
// Nothing calls the doors but the daemon's `doors.*` rows and the tests: the host's sweep and `kith_door.py` switch later.
// On Windows only its rows are served: a door's start stays refused by name until W27.
#[allow(
    dead_code,
    reason = "first callers are the host's door code after the switch"
)]
mod doors;
// Held terminals start on Unix only for now; elsewhere the relay has nothing to relay.
#[cfg_attr(not(unix), allow(dead_code))]
mod attach;
mod breaker;
mod db;
mod error;
mod gate;
mod holder_link;
mod kill_resend;
// `kith migrate --authority`: auth.json and the Keychain into core.db and the envelope (M2-8).
#[cfg(unix)]
mod import;
mod layout;
mod lock;
mod log;
mod marker;
mod migrations;
mod owner;
mod packages;
// A project's page: its kind binding and its sections' data (P2 of dynamic-ui); the daemon's `page.*` rows.
mod pages;
mod perms;
mod runs;
mod runsock;
mod runtools;
// Which modules are switched, on Windows (born switched, WI13); a Mac reads its cutover records.
mod switched;
// The revoke order (M3-10d): claims of the person and their bots, then their ask tree. First caller is the kith-auth bridge (M2-18).
#[allow(dead_code, reason = "first caller is the kith-auth bridge after M2-18")]
mod revoke_order;
// The agents' jobs.json indexed with the run state in core.db (M4-2); the host switches to it at M4-5.
#[allow(
    dead_code,
    reason = "first callers are M4-3 and M4-5; the rows are reached through Core::call"
)]
mod schedules;
// Held terminals start on Unix only for now; elsewhere `terminal.open` answers `direct` and most of it is unused.
#[cfg_attr(not(unix), allow(dead_code))]
mod terminal;
// Engine sessions held by the core (M3-6): built and tested, called by no start until the switch.
// Unix only for now, like `authority`: it reads through `kith_kernel::threads`, which is.
#[cfg(unix)]
#[allow(
    dead_code,
    reason = "first callers are the start protocol after the switch"
)]
mod transcripts;
// The claim path's read (`lease_held_for_non_owner`, `held_in`) and `restart` have no caller until M3 and the daemon start
// wire them; the rows reach the rest.
#[allow(dead_code)]
mod sync_lease;
// The host vault calls `secrets.open|get|put` (M2-7); `delete` and `list` wait for kith-auth and rollback (M2-18).
#[allow(dead_code, reason = "delete and list are M2-18's")]
mod secrets;

// The wake queue and waiters (M3-7): nothing calls them but the daemon's `wake.*` rows and the tests until the switch (M3-10).
#[allow(dead_code, reason = "first callers are the switch of kith-wake, M3-10")]
mod wake;

// The host's claim rows (M3-10f): called only by a host started with KITH_HOST_CORE_CLAIMS=1.
mod hostclaim;

#[cfg(all(test, unix))]
mod direct_park_tests;
#[cfg(test)]
mod runs_props;
#[cfg(all(test, unix))]
mod runsock_tests;
#[cfg(test)]
mod tests;

pub use daemon::Daemon;
pub use daemon::status;
pub use db::Core;
pub use error::Error;
pub use owner::Reached;
pub use runtools::set_kernel_finder;

/// Whether `hostclaim.enqueue` takes `source` as where a turn came from. The host's contract test asks this about every source it
/// can send, so a source only one side knows fails there and not at a person's first message in a room.
#[must_use]
pub fn is_turn_source(source: &str) -> bool {
    conversations::claims::SOURCES.contains(&source)
}

use kith_kernel::paths::Paths;

use db::{MIGRATIONS, Migration, Mode, Opened};
use layout::Layout;

/// What an embedded open found.
pub enum Embedded {
    /// The lock is ours; the core is open for this command. Dropping it releases the lock.
    Open(Box<Core>),
    /// A core (the daemon, or another embedded command) holds the lock. `pid` is its process when core.holder says.
    DaemonRunning { pid: Option<u32> },
}

/// What [`migrate`] did.
#[derive(Debug, PartialEq, Eq)]
pub struct Migrated {
    /// The schema core.db had, or `None` when it was just created.
    pub from: Option<i64>,
    pub to: i64,
}

/// What `kith migrate --authority` may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuthorityOptions {
    /// Print what would change and write nothing.
    pub dry_run: bool,
    /// Replace authority rows core.db already holds when they differ from auth.json (the default is to refuse).
    pub force: bool,
}

/// What [`migrate_authority`] did, one line each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthorityReport {
    pub dry_run: bool,
    /// Whether core.db (or the envelope) changed, or in a dry run would.
    pub changed: bool,
    /// The `VACUUM INTO` copy taken before the first write.
    pub backup: Option<std::path::PathBuf>,
    pub lines: Vec<String>,
}

/// How [`stateless_through_core`] ran a verb.
#[derive(Debug, PartialEq, Eq)]
pub enum Via {
    /// Inside an embedded core: lock held, core.db checked, generation bumped.
    Embedded,
    /// Without a core, for a reason that is no fault: a daemon holds the lock, or there is no core.db yet.
    Bare,
    /// Without a core because it would not open here (permissions, missing, swapped, corrupt, needs migration, binary
    /// older, I/O). The reason is one line in the core log; it is never silent.
    BareAfterError(String),
}

/// Starts the daemon's core: takes the lifetime lock for good, checks the file (`quick_check`), migrates an older
/// schema after `integrity_check` and a `VACUUM INTO` snapshot, and bumps the generation.
pub fn start(paths: &Paths) -> Result<Core, Error> {
    start_with(&Layout::new(&paths.machine), MIGRATIONS).map(|c| c.with_folders(paths))
}

/// `kith migrate`: the same as [`start`], released at once. Needs the lock, so a running daemon refuses it.
pub fn migrate(paths: &Paths) -> Result<Migrated, Error> {
    migrate_with(&Layout::new(&paths.machine), MIGRATIONS)
}

/// `kith migrate --authority`: imports auth.json's access tables into core.db and its profiles' Keychain items into the
/// secrets envelope (see `import`). Idempotent, never edits the sources, `VACUUM INTO` a backup before the first write, and
/// refuses rather than store an answer different from the file's. `ctx` says where the auth.json and the agents are.
#[cfg(unix)]
pub fn migrate_authority(
    paths: &Paths,
    ctx: &kith_kernel::secrets::Ctx,
    opts: AuthorityOptions,
) -> Result<AuthorityReport, Error> {
    import::run(
        &Layout::new(&paths.machine),
        ctx,
        opts,
        &import::items::Keychain,
        &mut import::items::OsEnvelope::default(),
    )
}

/// `kith migrate --schedules`: copies `kith-sched`'s state files (the last tick and each job's last run) into core.db
/// (see `import::schedules`). Idempotent, read-only on the sources, `--dry-run` writes nothing; jobs.json is not imported.
// Crate-private until `kith migrate` runs it (M3-10) and the host switches (M4-5); only the tests call it.
#[cfg(unix)]
#[allow(dead_code, reason = "first caller is M3-10 / M4-5")]
pub(crate) fn migrate_schedules(paths: &Paths, dry_run: bool) -> Result<AuthorityReport, Error> {
    import::schedules::run(&Layout::new(&paths.machine), &paths.machine, dry_run)
}

/// `kith kernel cutover ...` (M3-10a): the cutover framework's verbs (`step MODULE [--dry-run] [--force]`, `rollback MODULE
/// [--force]`, `status`, `check MODULE`, `modules`). Returns the lines to print. Takes the core's lifetime lock for the
/// verbs that write, so a running daemon refuses them.
#[cfg(unix)]
pub fn cutover(
    paths: &Paths,
    kernel: &std::path::Path,
    args: &[String],
) -> Result<Vec<String>, Error> {
    cutover::run(paths, kernel, args)
}

/// The `kith kernel version` tokens that depend on this build and not on the kernel's own table: `wake-runner` when the
/// wake step is allowed on this build (`RUNS_WAKE_TURNS`), which doctor reads.
#[must_use]
pub fn version_extras() -> &'static [&'static str] {
    #[cfg(unix)]
    {
        if cutover::modules::wake::RUNS_WAKE_TURNS {
            return &["wake-runner"];
        }
    }
    &[]
}

/// Puts the `wake` module's switch in place without the step's gates, for the host's own tests that start a core with the
/// wake queue switched (the record `kith migrate step wake` writes, and the marker in core.db). Not while a daemon holds the
/// core; never called outside tests.
#[cfg(unix)]
#[doc(hidden)]
pub fn mark_wake_switched_for_test(paths: &Paths) -> Result<(), Error> {
    let layout = Layout::new(&paths.machine);
    let mut core = start_with(&layout, MIGRATIONS)?;
    cutover::modules::wake::write_switched(&layout, &mut core, 1)
}

/// A Windows core has no cutover record (`switched.rs`); the host's tests that name this compile there and never run.
#[cfg(not(unix))]
#[doc(hidden)]
pub fn mark_wake_switched_for_test(_paths: &Paths) -> Result<(), Error> {
    Ok(())
}

/// [`cutover`] for the CLI, with the exit code: `(code, stdout lines, stderr lines)`. The `status MODULE | --json | --require`
/// questions answer by exit code, and `--json` goes to stdout whatever the code.
#[cfg(unix)]
pub fn cutover_outcome(
    paths: &Paths,
    kernel: &std::path::Path,
    args: &[String],
) -> Result<(i32, Vec<String>, Vec<String>), Error> {
    let o = cutover::run_outcome(paths, kernel, args)?;
    Ok((o.code, o.out, o.err))
}

/// Opens the core inside this process for one command.
pub fn open_embedded(paths: &Paths) -> Result<Embedded, Error> {
    match embedded_with(&Layout::new(&paths.machine), MIGRATIONS)? {
        Embedded::Open(c) => Ok(Embedded::Open(Box::new(c.with_folders(paths)))),
        busy @ Embedded::DaemonRunning { .. } => Ok(busy),
    }
}

/// What [`call_authority_embedded`] came to.
#[cfg(unix)]
#[derive(Debug)]
pub enum EmbeddedCall {
    /// The method ran in this process, under the core's lifetime lock.
    Answered(serde_json::Value),
    /// A daemon (or another embedded command) holds the lock: nothing ran; the caller asks the daemon.
    Busy,
    /// There is no core yet (a fresh install: no core.db, or an empty one, and no marker): nothing ran, and there is
    /// nothing to keep in step. A marker with no core.db is not this: the core existed and is lost (a restore), so the
    /// open refuses and the caller warns.
    NoCore(std::path::PathBuf),
}

/// The `people.*` writes [`call_authority_embedded`] runs: the ones that only narrow access (the M0a exception above).
pub const EMBEDDED_WRITES: &[&str] = &[
    "people.suspend",
    "people.undo",
    "people.removePerson",
    "people.removeBot",
    "people.revoke",
    // a revoke's claim sweep (`kith-sessions sweep` once the claims are the core's): it only ends access
    "claim.sweepPerson",
];

/// The reads `kith-auth` routes to the core on the authority tombstone (`ROUTED_READS` in the host's `core_front.rs`, which
/// a test holds to this list), answered with no daemon too. [`call_authority_embedded`] runs one only as a read
/// (`people.botsCap` with an `amount` sets the cap and is refused) and only with `viaSwitch: true`, so the core refuses it
/// unless authority is switched. `people.resolve` with `takeOnce` uses up a grant: a write that only narrows access, run
/// under the lock like the writes above.
pub const EMBEDDED_READS: &[&str] = &[
    "people.who",
    "people.granted",
    "people.may",
    "people.resolve",
    "people.listPeople",
    "people.retired",
    "people.budgets",
    "people.ledger",
    "people.botsCap",
    "people.personCap",
    "people.secretsView",
];

/// Whether `method` is one [`call_authority_embedded`] may run: a narrowing write or a routed read. A name check only
/// (the host's routing); the call itself also holds a read to its params.
pub fn embedded(method: &str) -> bool {
    EMBEDDED_WRITES.contains(&method) || EMBEDDED_READS.contains(&method)
}

/// Runs one owner write from [`EMBEDDED_WRITES`] or routed read from [`EMBEDDED_READS`] inside an embedded core, for a
/// caller that found no daemon (kith-auth's mirror of a revoke, and its routed reads). The same door as the daemon's: the method must exist and be open to the owner, the lock is the
/// one lock, and the generation is bumped. Never creates a core.db and never migrates one: those stay with the daemon
/// and `kith migrate`.
#[cfg(unix)]
pub fn call_authority_embedded(
    paths: &Paths,
    method: &str,
    params: &serde_json::Value,
) -> Result<EmbeddedCall, Error> {
    if !embedded(method) {
        return Err(Error::NoSuchMethod(format!(
            "kith-core: {method} is not a read or a write that only narrows access, so only the daemon runs it"
        )));
    }
    // A read goes through only as a read and only through the switch; the name alone would let `people.botsCap` with an
    // `amount` (a write that widens access) run here.
    if EMBEDDED_READS.contains(&method) {
        let via_switch = params.get("viaSwitch").and_then(serde_json::Value::as_bool) == Some(true);
        if !(via_switch && authority::call::is_read(method, params)) {
            return Err(Error::Refused(format!(
                "kith-core: {method} runs without a daemon only as a read through the switch (viaSwitch)"
            )));
        }
    }
    call::check(kith_api::Principal::Owner, method, params)?;
    let layout = Layout::new(&paths.machine);
    // A 0-byte file is what a failed first open leaves; with no marker it never held a core either.
    let empty = std::fs::metadata(&layout.db).map_or(true, |m| m.len() == 0);
    if empty && !layout.marker.exists() {
        return Ok(EmbeddedCall::NoCore(layout.dir));
    }
    match open_embedded(paths)? {
        // The claim sweep of a revoke with no daemon (P5): a claim transaction like the revoke itself, refused until the
        // claims are switched. The caller signals the kills it returns.
        Embedded::Open(mut core) if conversations::external::serves(method) => {
            conversations::external::call(&mut core, method, params).map(EmbeddedCall::Answered)
        }
        Embedded::Open(mut core) => {
            authority::call::call(&mut core, method, params).map(EmbeddedCall::Answered)
        }
        Embedded::DaemonRunning { .. } => Ok(EmbeddedCall::Busy),
    }
}

/// Runs one owner `account.*` call (`state`, `rows`, `pick`, and the writers `out`, `clear`, `usage`, `started`) inside an
/// embedded core, for the kernel verbs that find no daemon once `accounts` is switched (accounts-s1). The same door as the
/// daemon's: the method must exist and be open to the owner, and the lock is the one lock. Never creates a core.db and never
/// migrates one.
#[cfg(unix)]
pub fn call_account_embedded(
    paths: &Paths,
    method: &str,
    params: &serde_json::Value,
) -> Result<EmbeddedCall, Error> {
    if !accounts::call::serves(method) {
        return Err(Error::NoSuchMethod(format!(
            "kith-core: {method} is not an account method"
        )));
    }
    call::check(kith_api::Principal::Owner, method, params)?;
    let layout = Layout::new(&paths.machine);
    let empty = std::fs::metadata(&layout.db).map_or(true, |m| m.len() == 0);
    if empty && !layout.marker.exists() {
        return Ok(EmbeddedCall::NoCore(layout.dir));
    }
    match open_embedded(paths)? {
        Embedded::Open(core) => core
            .account_call(method, params)
            .map(EmbeddedCall::Answered),
        Embedded::DaemonRunning { .. } => Ok(EmbeddedCall::Busy),
    }
}

/// Runs `session.record` (transcripts P1) inside an embedded core, for a `SessionStart` hook that found no daemon. Takes the
/// lifetime lock WITHOUT waiting: a held lock is [`EmbeddedCall::Busy`] at once, nothing ran, and the hook's spool entry
/// stays for the daemon's drain (a hook has five seconds and must never stall a session). Never creates a core.db and
/// never migrates one. The answer is the daemon's: `{outcome}` or `{refused: invalid | not-serving, why}`.
#[cfg(unix)]
pub fn call_transcripts_embedded(
    paths: &Paths,
    method: &str,
    params: &serde_json::Value,
) -> Result<EmbeddedCall, Error> {
    if !transcripts::record::serves(method) {
        return Err(Error::NoSuchMethod(format!(
            "kith-core: {method} is not a transcripts method"
        )));
    }
    call::check(kith_api::Principal::Owner, method, params)?;
    let layout = Layout::new(&paths.machine);
    let empty = std::fs::metadata(&layout.db).map_or(true, |m| m.len() == 0);
    if empty && !layout.marker.exists() {
        return Ok(EmbeddedCall::NoCore(layout.dir));
    }
    match open_embedded(paths)? {
        Embedded::Open(mut core) => {
            transcripts::record::call(&mut core, params).map(EmbeddedCall::Answered)
        }
        Embedded::DaemonRunning { .. } => Ok(EmbeddedCall::Busy),
    }
}

/// Points the kernel's notes (a lock or write it could not do and carried on) at the core log for the rest of this
/// process: a kernel verb that does not go through the core (`kernel accounts`) calls this itself.
pub fn route_kernel_notes(paths: &Paths) {
    log::route_kernel_notes(&paths.logs);
}

/// The holder's folder and its secret file for this machine, the secret made if it is missing. The service layer names
/// them in the job that makes the holder the supervised root (`kith-holder supervise`), so the holder that job starts is
/// the one the daemon says hello to.
pub fn holder_files(paths: &Paths) -> Result<(std::path::PathBuf, std::path::PathBuf), Error> {
    let layout = Layout::new(&paths.machine);
    perms::ensure_dir(&layout.dir)?;
    holder_link::secret(&layout)?;
    Ok((layout.holder_dir, layout.holder_secret))
}

/// Runs a verb that touches NO core state (paths, engines, launch today) inside an embedded core, so the verbs already
/// switched to Rust go through the core's lock and checks. A verb that reads or writes core state must use
/// [`open_embedded`], which refuses instead of falling back. This helper goes when M0b/M0c give those verbs the
/// method table; until then it runs the verb bare when no core can open here:
/// - quietly, when a daemon holds the lock or there is no core.db yet (nothing is wrong);
/// - with one line in `core.log` (in the logs folder, never stdout) when the open failed, so a damaged or swapped
///   core.db does not go unnoticed until the daemon refuses to start.
pub fn stateless_through_core<T>(paths: &Paths, verb: impl FnOnce() -> T) -> (T, Via) {
    // The verb's kernel rules note a lock or write they could not do (the accounts state, the settings migration) here.
    log::route_kernel_notes(&paths.logs);
    // A read-only verb never creates the core as a side effect (a sandbox's state folder stays as it was): the daemon,
    // `kith migrate` or a first embedded open that needs it makes core.db, and only then do verbs pass through it.
    if !Layout::new(&paths.machine).db.is_file() {
        return (verb(), Via::Bare);
    }
    match open_embedded(paths) {
        Ok(Embedded::Open(core)) => {
            let out = verb();
            drop(core);
            (out, Via::Embedded)
        }
        Ok(Embedded::DaemonRunning { .. }) => (verb(), Via::Bare),
        Err(e) => {
            log::fell_back(&paths.logs, &e);
            let line = e.to_string();
            (verb(), Via::BareAfterError(line))
        }
    }
}

/// Calls a method of the table on the daemon of this machine, through the owner socket. `repeatable` says the method
/// may run twice without harm (a read): a broken connection is then retried once, as a restarting daemon needs. A write
/// is never sent a second time, whatever the connection did.
///
/// Where nothing answers (no daemon, a stale socket) the answer is [`Reached::NoDaemon`] and the caller runs the verb
/// embedded as it did before; where a daemon answers but disagrees about the protocol or the method table it is
/// [`Reached::Mismatch`] with a note, and nothing has run.
///
/// A core that answered `busy` or did not answer in time is not asked again at once: the process keeps one circuit
/// breaker per core, open for 1 s and doubling to 30 s, with one test call per window. While it is open the answer is
/// [`Reached::NoDaemon`] and nothing was sent. A `busy` answer (`Refused(Error::Busy)`) is never retried.
pub fn reach(paths: &Paths, method: &str, params: &serde_json::Value, repeatable: bool) -> Reached {
    owner::reach(&Layout::new(&paths.machine), method, params, repeatable)
}

/// [`reach`] as the host: proves the host secret instead of the owner token, so the daemon labels the connection `Host`
/// and answers the rows only the host may call (the `syncLease` writes, and `secrets.get`). The secret lives only in the
/// memory of the `kith serve` process whose own daemon ([`Daemon::spawn_as_host`]) holds the core lock: a process
/// without such a daemon (a CLI, a second serve) finds no secret and gets [`Reached::NoDaemon`]; a daemon that has no
/// Host (a standalone one) or is too old to know the principal gets [`Reached::Mismatch`] with the reason. Only `kith
/// serve` calls this, and the secret is never given to a run or child process.
/// A write is never sent twice (pass `repeatable: false`).
pub fn reach_as_host(
    paths: &Paths,
    method: &str,
    params: &serde_json::Value,
    repeatable: bool,
) -> Reached {
    owner::reach_as_principal(
        &Layout::new(&paths.machine),
        kith_api::Principal::Host,
        method,
        params,
        repeatable,
    )
}

/// A line in the core log for the CLI's side of the front (a daemon that disagrees about the version or the method
/// table), written once while it stays the same, so `kith paths` prints nothing about it.
pub fn note_once(paths: &Paths, note: &str) {
    log::note_once(&paths.logs, "front: ", &format!("front: {note}"));
}

pub(crate) fn start_with(layout: &Layout, migrations: &[Migration]) -> Result<Core, Error> {
    match db::open(layout, migrations, Mode::Daemon)? {
        Opened::Core(c) => Ok(*c),
        Opened::Busy(h) => Err(busy(h)),
    }
}

pub(crate) fn migrate_with(layout: &Layout, migrations: &[Migration]) -> Result<Migrated, Error> {
    let core = start_with(layout, migrations)?;
    Ok(Migrated {
        from: core.migrated_from(),
        to: core.schema_version(),
    })
}

pub(crate) fn embedded_with(layout: &Layout, migrations: &[Migration]) -> Result<Embedded, Error> {
    match db::open(layout, migrations, Mode::Embedded)? {
        Opened::Core(c) => Ok(Embedded::Open(c)),
        Opened::Busy(h) => Ok(Embedded::DaemonRunning {
            pid: h.map(|h| h.pid),
        }),
    }
}

pub(crate) fn busy(holder: Option<lock::Holder>) -> Error {
    let who = holder.map_or(String::new(), |h| format!(" (pid {})", h.pid));
    Error::AlreadyRunning(format!(
        "kith-core: another core{who} holds the lock; stop it first (kith serve stop)"
    ))
}
